//! The thread that draws. It waits for the display and for its own frames, and never for the thread of the window.

use crate::objc::{
    Block, Color, Id, Pool, Sel, Size, ask, ask_at, ask_f64, ask_rect, ask_u64, ask_with, class,
    sel, tell, tell_block, tell_color, tell_id, tell_id_and_u64, tell_size, tell_u64,
};
use crate::steps::{self, Intervals, PARTS, Visibility};
use crate::system::{clock_seconds, hurry, is_first_thread};
use std::collections::VecDeque;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

unsafe extern "C" {
    #[link_name = "objc_msgSend"]
    fn ask_until(to: Id, message: Sel, value: u64, milliseconds: u64) -> bool;
}

/// How many frames the GPU may still work on when the next one starts.
const FRAMES_IN_FLIGHT: u64 = 2;
/// Something is stuck if a frame takes this long.
const MOST_TIME: Duration = Duration::from_secs(5);
/// How long the thread does nothing before each frame of the step `stall`. It is more than a frame may be late.
const STALL: Duration = Duration::from_millis(60);
/// How often the thread looks whether the window can be seen again.
const HIDDEN_WAIT: Duration = Duration::from_millis(4);
/// The sizes of what is drawn into are multiples of this many pixels, so that they seldom change while the window's does.
const SIZE_STEP: f64 = 128.0;

const MTL_LOAD_ACTION_CLEAR: u64 = 2;
const MTL_STORE_ACTION_STORE: u64 = 1;
const MTL_COMMAND_BUFFER_STATUS_COMPLETED: u64 = 4;

/// Whether the window is about to close. The thread that draws ends then, and only after that may the layer go away.
pub static IS_CLOSING: AtomicBool = AtomicBool::new(false);

// ---- What the blocks say, which run on threads of the system

/// What the blocks have said since somebody last looked, and how much they did.
struct Said {
    /// The numbers of frames whose way has ended, and when they got to the display. That is 0 if they never did.
    shown: Vec<(u64, f64)>,
    /// The numbers of frames that the GPU is done with, and when it was
    drawn: Vec<(u64, f64)>,
    /// How many command buffers completed
    completed: u64,
    /// How many of them did with an error
    failed: u64,
    /// How many blocks ran on another thread than the first, as all of them do
    on_other_threads: u64,
}

static SAID: Mutex<Said> = Mutex::new(Said {
    shown: Vec::new(),
    drawn: Vec::new(),
    completed: 0,
    failed: 0,
    on_other_threads: 0,
});
static MORE_SAID: Condvar = Condvar::new();

fn said() -> MutexGuard<'static, Said> {
    SAID.lock().expect("a panic ends the program")
}

/// Waits until a condition holds for what the blocks have said. Gives whether it does.
fn wait_until(holds: impl Fn(&Said) -> bool) -> bool {
    let waited = MORE_SAID.wait_timeout_while(said(), MOST_TIME, |said| !holds(said));
    let (said, _) = waited.expect("a panic ends the program");
    holds(&said)
}

/// Metal calls this when the GPU is done with a frame.
extern "C" fn on_completed(block: &Block, buffer: Id) {
    // SAFETY: Metal gives the command buffer that the block was added to.
    let (status, end) = unsafe {
        (
            ask_u64(buffer, sel(c"status")),
            ask_f64(buffer, sel(c"GPUEndTime")),
        )
    };
    let mut said = said();
    said.drawn.push((block.number, end));
    said.completed += 1;
    said.failed += u64::from(status != MTL_COMMAND_BUFFER_STATUS_COMPLETED);
    said.on_other_threads += u64::from(!is_first_thread());
    MORE_SAID.notify_one();
}

/// Metal calls this when a frame has got to the display, or never will.
extern "C" fn on_shown(block: &Block, drawable: Id) {
    // SAFETY: Metal gives the drawable that the block was added to.
    let seconds = unsafe { ask_f64(drawable, sel(c"presentedTime")) };
    let mut said = said();
    said.shown.push((block.number, seconds));
    said.on_other_threads += u64::from(!is_first_thread());
    MORE_SAID.notify_one();
}

// ---- What came of the frames

/// A frame that is on its way to the display.
struct Sent {
    number: u64,
    step: usize,
    /// Since when the window could be seen when it was drawn
    visibility: Visibility,
    /// When this thread began with it, and when it gave it to the GPU
    begun: f64,
    given: f64,
    /// When the GPU was done with it, and when it got to the display, once that is known
    drawn: Option<f64>,
    shown: Option<f64>,
}

/// The frame that was shown last.
#[derive(Clone, Copy)]
struct Last {
    seconds: f64,
    step: usize,
    /// The number of the time in which the window could be seen then
    changes: u64,
}

/// What happened in a step.
struct Part {
    intervals: Intervals,
    /// The longest time for which the window could be seen with no frame of that time yet, or with none any more
    still: f64,
    /// How many frames were drawn and never shown
    unseen: u64,
    /// How often the size changed
    sizes: u64,
    /// For how many seconds the window could be seen, and for how many it could not
    seen: f64,
    hidden: f64,
}

/// What is known of all frames.
struct Tally {
    sent: VecDeque<Sent>,
    parts: Vec<Part>,
    last: Option<Last>,
    /// The time in which the window can be seen now, as far as the thread that draws has noticed
    open: Option<Visibility>,
    /// The shortest time between two frames of the display, in seconds
    period: f64,
}

impl Tally {
    fn new(period: f64) -> Self {
        let parts = (0..PARTS).map(|_| Part {
            intervals: Intervals::new(),
            still: 0.0,
            unseen: 0,
            sizes: 0,
            seen: 0.0,
            hidden: 0.0,
        });
        Tally {
            sent: VecDeque::new(),
            parts: parts.collect(),
            last: None,
            open: None,
            period,
        }
    }

    /// Takes what the blocks have said so far.
    fn collect(&mut self) {
        let mut said = said();
        // The block of the GPU comes first unless a frame is never shown, and then nobody needs its time.
        for (number, seconds) in said.drawn.drain(..) {
            if let Some(sent) = self.sent.iter_mut().find(|sent| sent.number == number) {
                sent.drawn = Some(seconds);
            }
        }
        for (number, seconds) in said.shown.drain(..) {
            let sent = self.sent.iter_mut().find(|sent| sent.number == number);
            sent.expect("a frame that was sent").shown = Some(seconds);
        }
        drop(said);
        // The blocks may come in another order than the frames.
        while let Some(sent) = self.sent.pop_front_if(|sent| sent.shown.is_some()) {
            match sent.shown {
                Some(seconds) if seconds > 0.0 => self.add_shown(&sent, seconds),
                _ => self.parts[sent.step].unseen += 1,
            }
        }
    }

    /// Adds the time from the last frame that was shown to this one, or from when the window could be seen.
    fn add_shown(&mut self, sent: &Sent, seconds: f64) {
        let Sent {
            step,
            visibility,
            begun,
            given,
            drawn,
            ..
        } = *sent;
        let Visibility { changes, since } = visibility;
        let part = &mut self.parts[step];
        match self.last {
            Some(last) if last.changes == changes => {
                if part.intervals.add(seconds - last.seconds, self.period) {
                    let (name, after) = (steps::name(step), last.seconds - since);
                    // From when the frame before was shown. So a time that is much above 0 is where this one was late.
                    let [begun, given, drawn, shown] =
                        [begun, given, drawn.unwrap_or(f64::NAN), seconds]
                            .map(|time| (time - last.seconds) * 1e3);
                    println!(
                        "{{\"lateDuring\":\"{name}\",\"secondsAfterItCouldBeSeen\":{after:.3},\"begun\":{begun:.2},\"given\":{given:.2},\"drawn\":{drawn:.2},\"shown\":{shown:.2}}}"
                    );
                }
            }
            _ => part.still = part.still.max(seconds - since),
        }
        self.last = Some(Last {
            seconds,
            step,
            changes,
        });
    }

    /// Notices whether the window can be seen. If the time in which it could is over, this waits for the frames of that, and adds
    /// the time after the last of them. Gives whether all of them came.
    fn look(&mut self, now: Visibility) -> bool {
        let Some(open) = self.open.filter(|open| open.changes != now.changes) else {
            self.open = Some(now).filter(|now| now.is_visible());
            return true;
        };
        self.open = Some(now).filter(|now| now.is_visible());
        let is_whole = self.wait_for_all();
        let last = self.last.filter(|last| last.changes == open.changes);
        let (step, seconds) = last.map_or((steps::current(), open.since), |last| {
            (last.step, last.seconds)
        });
        self.parts[step].still = self.parts[step].still.max(now.since - seconds);
        is_whole
    }

    /// Waits until no frame is on its way. Gives whether that is so.
    fn wait_for_all(&mut self) -> bool {
        self.collect();
        while !self.sent.is_empty() && wait_until(|said| !said.shown.is_empty()) {
            self.collect();
        }
        self.sent.is_empty()
    }

    fn print(&self) {
        for (
            step,
            Part {
                intervals,
                still,
                unseen,
                sizes,
                seen,
                hidden,
            },
        ) in self.parts.iter().enumerate()
        {
            let mut fields = String::new();
            intervals.write(&mut fields);
            let (name, still) = (steps::name(step), still * 1e3);
            println!(
                "{{\"step\":\"{name}\",{fields},\"still\":{still:.1},\"unseen\":{unseen},\"sizes\":{sizes},\"seen\":{seen:.2},\"hidden\":{hidden:.2}}}"
            );
        }
    }
}

// ---- Drawing

/// What the first thread gives the thread that draws. All of it lives until that thread has ended.
pub struct Surface {
    pub device: Id,
    pub layer: Id,
    /// The shortest time between two frames of the display, in seconds
    pub period: f64,
}

// SAFETY: a layer and a device may be used on any thread, and only one at a time uses these.
unsafe impl Send for Surface {}

/// Draws until the window is about to close, and prints how regular the frames were. Gives whether nothing got stuck or failed.
pub fn draw(surface: Surface) -> bool {
    hurry();
    let Surface {
        device,
        layer,
        period,
    } = surface;
    // SAFETY: the device has these methods, and gives objects that live until this thread releases them.
    let (queue, event) = unsafe {
        (
            ask(device, sel(c"newCommandQueue")),
            ask(device, sel(c"newSharedEvent")),
        )
    };
    let mut tally = Tally::new(period);
    let mut size = Size {
        width: 0.0,
        height: 0.0,
    };
    // How many frames were drawn, and how often the layer had nothing to draw into
    let (mut number, mut missing) = (0u64, 0u64);
    let (mut before, mut is_stuck) = (Instant::now(), false);
    while !IS_CLOSING.load(Ordering::Acquire) && !is_stuck {
        let begun = clock_seconds();
        let step = steps::current();
        let now = Instant::now();
        let passed = (now - before).as_secs_f64();
        before = now;
        let visibility = steps::visibility();
        is_stuck = !tally.look(visibility);
        if !visibility.is_visible() {
            tally.parts[step].hidden += passed;
            thread::sleep(HIDDEN_WAIT);
            continue;
        }
        tally.parts[step].seen += passed;
        if steps::name(step) == "stall" {
            thread::sleep(STALL);
        }
        let pool = Pool::new();
        // SAFETY: each message goes to an object that has it, with the types that the headers of the SDK give it. What the pool
        // owns isn't used after it.
        unsafe {
            is_stuck |= !wait_for(event, (number + 1).saturating_sub(FRAMES_IN_FLIGHT));
            let wanted = wanted_size(layer);
            if wanted != size {
                // A new size makes the layer forget the frames that it hasn't shown yet.
                is_stuck |= !tally.wait_for_all();
                tell_size(layer, sel(c"setDrawableSize:"), wanted);
                size = wanted;
                tally.parts[step].sizes += 1;
            }
            let drawable = ask(layer, sel(c"nextDrawable"));
            if drawable == ptr::null_mut() {
                missing += 1;
            } else {
                number += 1;
                draw_frame(queue, event, drawable, number);
                tally.sent.push_back(Sent {
                    number,
                    step,
                    visibility,
                    begun,
                    given: clock_seconds(),
                    drawn: None,
                    shown: None,
                });
            }
        }
        drop(pool);
        tally.collect();
    }
    if is_stuck {
        println!(
            "{{\"stuckAtFrame\":{number},\"during\":\"{}\"}}",
            steps::name(steps::current())
        );
    }
    // The layer may only go away once the GPU is done with it. The blocks come after the event.
    // SAFETY: both were made here, and nothing uses them after this.
    unsafe {
        is_stuck |= !wait_for(event, number);
        tell(event, sel(c"release"));
        tell(queue, sel(c"release"));
    }
    is_stuck |= !wait_until(|said| said.completed == number);
    let end = Visibility {
        changes: u64::MAX - 1,
        since: clock_seconds(),
    };
    is_stuck |= !tally.look(end);
    tally.print();
    let (
        period,
        Said {
            completed,
            failed,
            on_other_threads,
            ..
        },
    ) = (period * 1e3, &*said());
    println!(
        "{{\"frames\":{number},\"completed\":{completed},\"failed\":{failed},\"onOtherThreads\":{on_other_threads},\"withoutDrawable\":{missing},\"period\":{period:.3}}}"
    );
    !is_stuck && *failed == 0
}

/// Waits until the GPU is done with a frame. Gives whether it is.
///
/// # Safety
///
/// The event has to be a shared one.
unsafe fn wait_for(event: Id, number: u64) -> bool {
    let most = MOST_TIME.as_millis() as u64;
    // SAFETY: the caller gives an event that has this method.
    unsafe {
        ask_until(
            event,
            sel(c"waitUntilSignaledValue:timeoutMS:"),
            number,
            most,
        )
    }
}

/// The size in pixels to draw at, which is that of the layer or a bit more.
///
/// # Safety
///
/// It has to be a layer.
unsafe fn wanted_size(layer: Id) -> Size {
    // SAFETY: the caller gives a layer, which has both.
    let (bounds, scale) = unsafe {
        (
            ask_rect(layer, sel(c"bounds")),
            ask_f64(layer, sel(c"contentsScale")),
        )
    };
    let pixels = |points: f64| (points * scale / SIZE_STEP).ceil().max(1.0) * SIZE_STEP;
    Size {
        width: pixels(bounds.width),
        height: pixels(bounds.height),
    }
}

/// Fills a drawable with a color that depends on the number of the frame, and has it shown.
///
/// # Safety
///
/// All have to be the objects that their names say.
unsafe fn draw_frame(queue: Id, event: Id, drawable: Id, number: u64) {
    let (completed, shown) = (
        Block::new(on_completed, number),
        Block::new(on_shown, number),
    );
    let part = |offset: f64| 0.5 + 0.5 * (number as f64 / 120.0 + offset).sin();
    let color = Color {
        red: part(0.0),
        green: part(2.1),
        blue: part(4.2),
        alpha: 1.0,
    };
    // SAFETY: the types are those of the headers. Metal copies both blocks, and keeps what the frame uses until it is done.
    unsafe {
        let pass = ask(
            class(c"MTLRenderPassDescriptor"),
            sel(c"renderPassDescriptor"),
        );
        let target = ask_at(
            ask(pass, sel(c"colorAttachments")),
            sel(c"objectAtIndexedSubscript:"),
            0,
        );
        tell_id(target, sel(c"setTexture:"), ask(drawable, sel(c"texture")));
        tell_u64(target, sel(c"setLoadAction:"), MTL_LOAD_ACTION_CLEAR);
        tell_u64(target, sel(c"setStoreAction:"), MTL_STORE_ACTION_STORE);
        tell_color(target, sel(c"setClearColor:"), color);
        let buffer = ask(queue, sel(c"commandBuffer"));
        let encoder = ask_with(buffer, sel(c"renderCommandEncoderWithDescriptor:"), pass);
        tell(encoder, sel(c"endEncoding"));
        tell_block(buffer, sel(c"addCompletedHandler:"), &completed);
        tell_block(drawable, sel(c"addPresentedHandler:"), &shown);
        tell_id(buffer, sel(c"presentDrawable:"), drawable);
        tell_id_and_u64(buffer, sel(c"encodeSignalEvent:value:"), event, number);
        tell(buffer, sel(c"commit"));
    }
}
