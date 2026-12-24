//! Three ways to fail. macOS writes a report of each, which has to name every function of this program that was active.

use crate::system::Page;
use std::hint::black_box;
use std::thread;

unsafe extern "C" {
    /// Calls a function with a value, and gives one more than what that gave.
    safe fn call_back(function: extern "C" fn(u32) -> u32, value: u32) -> u32;
}

const STACK_BYTES: usize = 8 << 20;

/// Fails as it is told to. Gives whether that is a way that there is, which nobody learns if it is.
#[inline(never)]
pub fn fail(way: &str) -> bool {
    match way {
        "panic" => println!("{}", panic_below_c(7)),
        "overflow" => println!("{}", overflow_on_a_thread(7)),
        "read" => println!("{}", read_after_the_end()),
        _ => return false,
    }
    true
}

// ---- A panic in a function that C has called

#[inline(never)]
fn panic_below_c(value: u32) -> u32 {
    call_back(called_by_c, value) ^ 1
}

#[inline(never)]
extern "C" fn called_by_c(value: u32) -> u32 {
    index_too_far(&[1, 2, 3], value as usize).wrapping_mul(3)
}

#[inline(never)]
fn index_too_far(values: &[u32], at: usize) -> u32 {
    values[at] ^ 5
}

// ---- A stack overflow on a thread of ours

#[inline(never)]
fn overflow_on_a_thread(value: u64) -> u64 {
    let builder = thread::Builder::new()
        .name("deep".into())
        .stack_size(STACK_BYTES);
    let thread = builder
        .spawn(move || start_descent(value))
        .expect("a thread");
    thread.join().expect("the thread ends the program first")
}

#[inline(never)]
fn start_descent(value: u64) -> u64 {
    descend(value) ^ 3
}

/// Calls itself until the stack is full.
#[inline(never)]
fn descend(depth: u64) -> u64 {
    if depth == u64::MAX {
        return 0;
    }
    descend(depth + 1).rotate_left(3) ^ depth
}

// ---- A read of memory that was given back

#[inline(never)]
fn read_after_the_end() -> u32 {
    let page = Page::new();
    let start = page.start.cast::<u32>().cast_const();
    drop(page);
    read_at(start).wrapping_add(2)
}

#[inline(never)]
fn read_at(place: *const u32) -> u32 {
    // SAFETY: there is none. This is the failure that the report has to be about.
    // Without `black_box`, LLVM has the caller read, and gives this function the number.
    unsafe { black_box(place).read() }
}
