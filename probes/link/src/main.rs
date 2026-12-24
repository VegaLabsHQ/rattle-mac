//! Calls a function of each kind of library that a program can be linked with, and prints what it gives.

use std::ffi::{CStr, c_char, c_int, c_long, c_void};
use std::ptr;

/// A point as `native/sum.c` has it.
#[repr(C)]
struct Point {
    x: f64,
    y: f64,
}

unsafe extern "C" {
    // AppKit
    safe fn NSBitsPerPixelFromDepth(depth: c_int) -> c_long;

    // Metal
    safe fn MTLCreateSystemDefaultDevice() -> *mut c_void;

    // Objective-C, by the types that this message has
    #[link_name = "objc_msgSend"]
    fn send_for_object(receiver: *mut c_void, message: *const c_void) -> *mut c_void;
    #[link_name = "objc_msgSend"]
    fn send_for_text(receiver: *mut c_void, message: *const c_void) -> *const c_char;
    fn sel_registerName(name: *const c_char) -> *const c_void;

    // The files of `native`
    safe fn sum_of(point: Point, factor: f64) -> f64;
    fn count_words(text: *const c_char) -> usize;
}

/// `NSWindowDepthTwentyfourBitRGB`: 8 bits for each of three colors.
const DEPTH: c_int = 0x208;

fn device_name() -> String {
    let device = MTLCreateSystemDefaultDevice();
    if device == ptr::null_mut() {
        return String::from("there is no device");
    }
    let name = unsafe {
        let name = send_for_object(device, sel_registerName(c"name".as_ptr()));
        send_for_text(name, sel_registerName(c"UTF8String".as_ptr()))
    };
    let name = unsafe { CStr::from_ptr(name) };
    name.to_string_lossy().into_owned()
}

fn main() {
    println!("AppKit: {} bits per pixel", NSBitsPerPixelFromDepth(DEPTH));
    println!("Metal: {}", device_name());
    println!("C: {}", sum_of(Point { x: 1.5, y: 2.0 }, 4.0));
    println!("C++: {} words", unsafe { count_words(c"one two  three".as_ptr()) });
}
