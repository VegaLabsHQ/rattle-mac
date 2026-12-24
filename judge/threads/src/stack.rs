//! Runs out of stack with frames of some size.
//! usage: stack THREAD BYTES FILE [real|control]
//!
//! THREAD is `first` or `spawned`. FILE is mapped right below the guard of its stack, and then the program calls itself without end, with an
//! array of BYTES in each frame. With `real`, the signal ends the program as it would any other, and macOS writes a crash report. With
//! `control`, the program first writes below the guard.

use std::fs::File;
use std::hint::black_box;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::thread;

unsafe extern "C" {
    /// `parts/watch.c`
    fn judge_end_quietly();
    fn judge_keep_free(size: u64) -> i32;
    fn judge_watch_below(file: i32) -> i64;
    fn judge_step_over();
}

/// Touches only the far end of its frame before it goes on, as the worst code would.
#[inline(never)]
fn dive<const BYTES: usize>(depth: u64) -> u64 {
    let mut frame: MaybeUninit<[u8; BYTES]> = MaybeUninit::uninit();
    let end = black_box(frame.as_mut_ptr() as *mut u8);
    unsafe { *end = depth as u8 };
    let below = dive::<BYTES>(black_box(depth) + 1);
    // It is still needed after the call, so no compiler can make a loop of this.
    below + unsafe { *black_box(end) } as u64
}

macro_rules! sizes {
    ($($BYTES:literal)*) => {
        fn overflow(bytes: usize) -> u64 {
            match bytes {
                $($BYTES => dive::<$BYTES>(1),)*
                _ => panic!("no function has a frame of {bytes} bytes"),
            }
        }

        const SIZES: &[usize] = &[$($BYTES),*];
    };
}

// The guard of a stack has 16,384 bytes, except below the first thread.
sizes! {
    16 32 48 64 96 128 256 512 1000 1024
    2048 4000 4096 4112 8192 12288 16000 16352 16368 16384
    16400 16416 16448 20480 24576 32704 32752 32768 32784 32832
    49152 65520 65536 65552 98304 131056 131072 131088 196608 262144
}

fn run(bytes: usize, path: &str, is_control: bool) -> u64 {
    let file = File::options().read(true).write(true).open(path).expect("the file to map");
    let guard = unsafe { judge_watch_below(file.as_raw_fd()) };
    assert!(guard > 0, "the file can't be mapped below the guard: {guard}");
    println!("guard {guard}");
    if is_control {
        unsafe { judge_step_over() };
    }
    overflow(bytes)
}

fn main() {
    let words: Vec<String> = std::env::args().collect();
    if words.len() == 1 {
        for size in SIZES {
            println!("{size}");
        }
        return;
    }
    let (bytes, path) = (words[2].parse().expect("a size"), words[3].clone());
    let mode = words.get(4).cloned().unwrap_or_default();
    if mode != "real" {
        unsafe { judge_end_quietly() };
    }
    let is_control = mode == "control";
    let end = match words[1].as_str() {
        "first" => run(bytes, &path, is_control),
        "spawned" => {
            let below = std::fs::metadata(&path).expect("the file to map").len();
            assert!(unsafe { judge_keep_free(below) } == 0, "no addresses are free");
            thread::spawn(move || run(bytes, &path, is_control)).join().expect("it doesn't panic")
        }
        _ => panic!("the thread is `first` or `spawned`"),
    };
    println!("it came back with {end}");
}
