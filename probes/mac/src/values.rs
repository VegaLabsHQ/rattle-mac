//! Prints what the frameworks and C give, without a window. Both compilers have to print the same bytes, so nothing here depends on the time.

use crate::objc::{
    MTLCreateSystemDefaultDevice, Pool, Rect, ask, ask_f64, ask_rect, ask_text_of, class, sel,
    string, text,
};
use crate::system::{Page, clock_nanoseconds};
use std::ffi::{c_int, c_void};
use std::ptr;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Two<T>(T, T);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Three<T>(T, T, T);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Four<T>(T, T, T, T);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Six<T>(T, T, T, T, T, T);

unsafe extern "C" {
    // `echo.c`
    safe fn echo_two_floats(by: i32, it: Two<f64>) -> Two<f64>;
    safe fn echo_four_floats(by: i32, it: Four<f64>) -> Four<f64>;
    safe fn echo_16(by: i32, it: Two<u64>) -> Two<u64>;
    safe fn echo_24(by: i32, it: Three<u64>) -> Three<u64>;
    safe fn echo_32(by: i32, it: Four<u64>) -> Four<u64>;
    safe fn echo_48(by: i32, it: Six<u64>) -> Six<u64>;

    // libSystem
    safe fn pthread_jit_write_protect_np(is_protected: c_int);
    fn sys_icache_invalidate(start: *mut c_void, size: usize);
}

/// `mov w0, #N` for some N, and `ret`
const fn code_that_gives(number: u16) -> [u32; 2] {
    [0x5280_0000 | (number as u32) << 5, 0xd65f_03c0]
}

type Generated = extern "C" fn() -> u32;

pub fn print() -> bool {
    print_echoes();
    let pool = Pool::new();
    print_frameworks();
    drop(pool);
    println!("generated code: {:?}", call_generated_code());
    true
}

fn print_echoes() {
    println!("2 x f64: {:?}", echo_two_floats(3, Two(1.5, -2.25)));
    println!(
        "4 x f64: {:?}",
        echo_four_floats(3, Four(1.5, -2.25, 1e300, 0.1))
    );
    println!("16 bytes: {:?}", echo_16(3, Two(11, 12)));
    println!("24 bytes: {:?}", echo_24(3, Three(11, 12, 13)));
    println!("32 bytes: {:?}", echo_32(3, Four(11, 12, 13, 14)));
    println!("48 bytes: {:?}", echo_48(3, Six(11, 12, 13, 14, 15, 16)));
}

fn print_frameworks() {
    // SAFETY: each message goes to an object that has it, with the types that the headers of the SDK give it.
    unsafe {
        let Rect {
            x,
            y,
            width,
            height,
        } = ask_rect(ask(class(c"NSScreen"), sel(c"mainScreen")), sel(c"frame"));
        println!("NSScreen: {x:?} {y:?} {width:?} {height:?}");

        // Two Hangul syllables and an emoji, which are 3, 3 and 4 bytes
        let greeting = "Rattle \u{D55C}\u{AE00} \u{1F980}";
        let upper = ask(string(greeting), sel(c"uppercaseString"));
        println!("NSString: {} {}", text(string(greeting)), text(upper));

        let device = MTLCreateSystemDefaultDevice();
        println!(
            "Metal: {}",
            if device == ptr::null_mut() {
                String::from("no device")
            } else {
                text(ask(device, sel(c"name")))
            }
        );
        println!("a class: {}", ask_text_of(class(c"NSProcessInfo")));

        let info = ask(class(c"NSProcessInfo"), sel(c"processInfo"));
        let before = clock_nanoseconds();
        let uptime = ask_f64(info, sel(c"systemUptime"));
        // The clock leaves out what is less than a nanosecond, and the uptime has it. So the reading stands for all of its nanosecond.
        let end = clock_nanoseconds() + 1;
        println!(
            "NSProcessInfo: the uptime is between two readings of the clock: {}",
            before as f64 / 1e9 <= uptime && uptime < end as f64 / 1e9
        );
    }
}

/// Writes a function into memory that may be executed, and calls it. Then another one is written to the same place, which the processor
/// only sees if it forgets the first.
fn call_generated_code() -> [u32; 2] {
    let page = Page::for_code();
    [42, 43].map(|number| {
        let code = code_that_gives(number);
        // SAFETY: nothing else uses the page. It is written while this thread may write it, and executed after that.
        unsafe {
            pthread_jit_write_protect_np(0);
            page.start.cast::<[u32; 2]>().write(code);
            pthread_jit_write_protect_np(1);
            sys_icache_invalidate(page.start, size_of_val(&code));
            // Rattle has no `transmute`, but a function pointer is an address, and can be read as one.
            let function = (&raw const page.start).cast::<Generated>().read();
            function()
        }
    })
}
