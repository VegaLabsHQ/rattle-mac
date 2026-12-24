//! Plays a sine. The queue has a thread of its own, which calls a function of ours for each buffer that it has played, and that fills the
//! buffer again.

use crate::frames::IS_CLOSING;
use std::f64::consts::TAU;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::sleep;
use std::time::Duration;

type Queue = *mut c_void;

/// `AudioStreamBasicDescription`
#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits_per_channel: u32,
    reserved: u32,
}

/// `AudioQueueBuffer`
#[repr(C)]
struct Buffer {
    capacity: u32,
    data: *mut f32,
    size: u32,
    user_data: *mut c_void,
    description_capacity: u32,
    descriptions: *mut c_void,
    description_count: u32,
}

/// `AudioTimeStamp`, whose first field is the time in frames
#[repr(C)]
#[derive(Default)]
struct TimeStamp {
    frames: f64,
    others: [u64; 7],
}

/// `AudioQueueLevelMeterState`
#[repr(C)]
#[derive(Default)]
struct Level {
    average: f32,
    peak: f32,
}

unsafe extern "C" {
    // AudioToolbox
    fn AudioQueueNewOutput(
        format: &Format,
        callback: extern "C" fn(*mut c_void, Queue, *mut Buffer),
        user_data: *mut c_void,
        run_loop: *mut c_void,
        mode: *mut c_void,
        flags: u32,
        queue: &mut Queue,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, bytes: u32, buffer: &mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(
        queue: Queue,
        buffer: *mut Buffer,
        count: u32,
        descriptions: *const c_void,
    ) -> i32;
    fn AudioQueueCreateTimeline(queue: Queue, timeline: &mut *mut c_void) -> i32;
    fn AudioQueueGetCurrentTime(
        queue: Queue,
        timeline: *mut c_void,
        time: &mut TimeStamp,
        is_discontinuous: &mut u8,
    ) -> i32;
    fn AudioQueueSetProperty(queue: Queue, property: u32, data: *const c_void, size: u32) -> i32;
    fn AudioQueueGetProperty(queue: Queue, property: u32, data: *mut c_void, size: &mut u32)
    -> i32;
    fn AudioQueueSetParameter(queue: Queue, parameter: u32, value: f32) -> i32;
    fn AudioQueueStart(queue: Queue, at: *const TimeStamp) -> i32;
    fn AudioQueueStop(queue: Queue, is_immediate: u8) -> i32;
    fn AudioQueueDispose(queue: Queue, is_immediate: u8) -> i32;
}

const RATE: u32 = 44_100;
const BLOCK_FRAMES: u32 = 1024;
const BLOCKS: usize = 4;
const PITCH: f64 = 440.0;
/// It is quiet, since somebody works on this computer.
const LOUDNESS: f32 = 0.05;
/// How long it can be heard while there is a window. The thread goes on without a sound after that.
const HEARD_BLOCKS: u64 = 5 * RATE as u64 / BLOCK_FRAMES as u64;
/// Something is wrong if the queue asks for no block for this long.
const MOST_SILENCE: Duration = Duration::from_secs(5);
/// How long to wait between two looks at how far the queue is.
const LOOK_AGAIN: Duration = Duration::from_millis(10);

const FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
/// Floats with nothing between them
const FLAGS_FLOAT_PACKED: u32 = 1 | 8;
const PROPERTY_ENABLE_LEVEL_METERING: u32 = u32::from_be_bytes(*b"aqme");
const PROPERTY_CURRENT_LEVEL_METER: u32 = u32::from_be_bytes(*b"aqmv");
const PARAMETER_VOLUME: u32 = 1;

/// Ends the program unless a function of AudioToolbox has done its work.
fn require(status: i32, what: &str) {
    assert!(status == 0, "{what} gave {status}");
}

/// What the callback works with. While the queue plays, nothing else touches it.
struct Player {
    timeline: *mut c_void,
    /// After how many blocks it is silent
    heard: u64,
    /// For how many blocks the queue told its time, and how often that has jumped
    timed: u64,
    gaps: u64,
    peak: f32,
}

/// How many blocks were given to the queue.
static GIVEN: AtomicU64 = AtomicU64::new(0);
/// Whether the queue gets no more of them.
static IS_OVER: AtomicBool = AtomicBool::new(false);

/// Plays for some seconds.
pub fn play(seconds: u64) -> bool {
    let blocks = seconds * u64::from(RATE) / u64::from(BLOCK_FRAMES);
    play_while(|number| number < blocks, blocks)
}

/// Plays until the window is about to close. Only the start can be heard.
pub fn play_until_closing() -> bool {
    play_while(|_| !IS_CLOSING.load(Ordering::Acquire), HEARD_BLOCKS)
}

/// Plays while a condition holds for the number of blocks, and has the first of them heard. Gives whether the queue went on asking for more.
fn play_while(goes_on: impl Fn(u64) -> bool, heard: u64) -> bool {
    let bytes = BLOCK_FRAMES * 4;
    let format = Format {
        rate: f64::from(RATE),
        id: FORMAT_LINEAR_PCM,
        flags: FLAGS_FLOAT_PACKED,
        bytes_per_packet: 4,
        frames_per_packet: 1,
        bytes_per_frame: 4,
        channels: 1,
        bits_per_channel: 32,
        reserved: 0,
    };
    let mut player = Player {
        timeline: ptr::null_mut(),
        heard,
        timed: 0,
        gaps: 0,
        peak: 0.0,
    };
    let player = &raw mut player;
    let mut queue = ptr::null_mut();
    let mut is_late = false;
    // SAFETY: the types are those of the headers. The queue has the player and the buffers from its start to its end, and this
    // function touches them only before and after that.
    unsafe {
        require(
            AudioQueueNewOutput(
                &format,
                on_played,
                player.cast(),
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                &mut queue,
            ),
            "AudioQueueNewOutput",
        );
        require(
            AudioQueueSetProperty(
                queue,
                PROPERTY_ENABLE_LEVEL_METERING,
                (&raw const ENABLED).cast(),
                4,
            ),
            "level metering",
        );
        require(
            AudioQueueCreateTimeline(queue, &mut (*player).timeline),
            "AudioQueueCreateTimeline",
        );
        for _ in 0..BLOCKS {
            let mut buffer = ptr::null_mut();
            require(
                AudioQueueAllocateBuffer(queue, bytes, &mut buffer),
                "AudioQueueAllocateBuffer",
            );
            give(queue, buffer);
        }
        require(AudioQueueStart(queue, ptr::null()), "AudioQueueStart");
    }
    let (mut before, mut silence) = (0, Duration::ZERO);
    loop {
        let given = GIVEN.load(Ordering::Acquire);
        if !goes_on(given) {
            break;
        }
        silence = if given == before {
            silence + LOOK_AGAIN
        } else {
            Duration::ZERO
        };
        if silence > MOST_SILENCE {
            is_late = true;
            break;
        }
        before = given;
        sleep(LOOK_AGAIN);
    }
    IS_OVER.store(true, Ordering::Release);
    // SAFETY: once the queue has stopped, it calls nothing of ours any more, so the player is this function's again.
    let Player {
        timed, gaps, peak, ..
    } = unsafe {
        require(AudioQueueStop(queue, 1), "AudioQueueStop");
        require(AudioQueueDispose(queue, 1), "AudioQueueDispose");
        player.read()
    };
    let blocks = GIVEN.load(Ordering::Acquire);
    println!(
        "{{\"blocks\":{blocks},\"timed\":{timed},\"gaps\":{gaps},\"peak\":{peak:.4},\"loudness\":{LOUDNESS}}}"
    );
    !is_late
}

/// The queue has played a buffer.
extern "C" fn on_played(player: *mut c_void, queue: Queue, buffer: *mut Buffer) {
    if IS_OVER.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: the queue gives back the player and the buffer that it was given, and calls this on one thread only.
    unsafe {
        give(queue, buffer);
        let player = &mut *player.cast::<Player>();
        if GIVEN.load(Ordering::Relaxed) == player.heard {
            require(
                AudioQueueSetParameter(queue, PARAMETER_VOLUME, 0.0),
                "the volume",
            );
        }
        let (mut time, mut is_discontinuous) = (TimeStamp::default(), 0u8);
        // It has no time yet while it starts.
        if AudioQueueGetCurrentTime(queue, player.timeline, &mut time, &mut is_discontinuous) == 0 {
            player.timed += 1;
            player.gaps += u64::from(is_discontinuous != 0);
        }
        let (mut level, mut size) = (Level::default(), 8u32);
        require(
            AudioQueueGetProperty(
                queue,
                PROPERTY_CURRENT_LEVEL_METER,
                (&raw mut level).cast(),
                &mut size,
            ),
            "the level",
        );
        player.peak = player.peak.max(level.peak);
    }
}

/// Fills a buffer with the next block and gives it to the queue.
///
/// # Safety
///
/// The buffer has to be one of this queue, which doesn't have it now.
unsafe fn give(queue: Queue, buffer: *mut Buffer) {
    // SAFETY: the caller gives such a buffer.
    unsafe {
        fill(buffer, GIVEN.fetch_add(1, Ordering::AcqRel));
        require(
            AudioQueueEnqueueBuffer(queue, buffer, 0, ptr::null()),
            "AudioQueueEnqueueBuffer",
        );
    }
}

static ENABLED: u32 = 1;

/// Writes the part of the sine that belongs to a block.
///
/// # Safety
///
/// It has to be a buffer for a block that the queue doesn't have.
unsafe fn fill(buffer: *mut Buffer, number: u64) {
    let first = number * u64::from(BLOCK_FRAMES);
    for frame in 0..BLOCK_FRAMES {
        // The pitch is a whole number of waves in each second, so the phase starts again after one.
        let time = ((first + u64::from(frame)) % u64::from(RATE)) as f64 / f64::from(RATE);
        // SAFETY: the caller gives a buffer that has room for this many.
        unsafe {
            (*buffer)
                .data
                .add(frame as usize)
                .write((time * PITCH * TAU).sin() as f32 * LOUDNESS)
        };
    }
    // SAFETY: as above.
    unsafe { (*buffer).size = BLOCK_FRAMES * 4 };
}
