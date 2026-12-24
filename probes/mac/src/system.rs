//! What the program needs of macOS below the frameworks: pages, a clock, its own memory, and the priority of a thread.

use std::ffi::{c_int, c_long, c_void};
use std::ptr;

unsafe extern "C" {
    fn mmap(
        at: *mut c_void,
        size: usize,
        protection: c_int,
        flags: c_int,
        file: c_int,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(at: *mut c_void, size: usize) -> c_int;
    safe fn sysconf(name: c_int) -> c_long;

    safe fn clock_gettime_nsec_np(clock: c_int) -> u64;
    safe fn pthread_set_qos_class_self_np(class: u32, below: c_int) -> c_int;

    safe fn pthread_main_np() -> c_int;

    safe fn getpid() -> c_int;
    fn proc_pid_rusage(process: c_int, version: c_int, usage: *mut Usage) -> c_int;
}

/// `struct rusage_info_v0`, whose first field has 16 bytes
#[repr(C)]
#[derive(Default)]
struct Usage {
    id: [u64; 2],
    times: [u64; 2],
    wakes: [u64; 2],
    page_ins: u64,
    wired: u64,
    resident: u64,
    footprint: u64,
    start_and_exit: [u64; 2],
}

const PROT_READ_WRITE: c_int = 1 | 2;
const PROT_EXEC: c_int = 4;
/// `MAP_PRIVATE | MAP_ANON`
const MAP_PRIVATE_ANON: c_int = 0x0002 | 0x1000;
const MAP_JIT: c_int = 0x0800;
const SC_PAGESIZE: c_int = 29;

/// The clock of AppKit and Metal: whole nanoseconds since the computer started, without the time in which it slept.
pub fn clock_nanoseconds() -> u64 {
    const CLOCK_UPTIME_RAW: c_int = 8;
    clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
}

/// The same in seconds, as events and frames have it.
pub fn clock_seconds() -> f64 {
    clock_nanoseconds() as f64 / 1e9
}

/// Whether this is the thread that the process started with.
pub fn is_first_thread() -> bool {
    pthread_main_np() != 0
}

/// Says that somebody notices if this thread is late. It then runs before those that only compute.
pub fn hurry() {
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    let status = pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    assert!(status == 0, "the thread has the priority that it had");
}

/// How many bytes of memory this process has, as macOS counts them against it.
pub fn footprint() -> u64 {
    const RUSAGE_INFO_V0: c_int = 0;
    let mut usage = Usage::default();
    // SAFETY: the struct is the one of this version.
    let status = unsafe { proc_pid_rusage(getpid(), RUSAGE_INFO_V0, &raw mut usage) };
    assert!(status == 0, "macOS doesn't tell the memory of this process");
    usage.footprint
}

/// A page that is given back when this is dropped.
pub struct Page {
    pub start: *mut c_void,
    size: usize,
}

impl Page {
    /// A page for data.
    pub fn new() -> Self {
        Page::map(PROT_READ_WRITE, MAP_PRIVATE_ANON)
    }

    /// A page for machine code that this program writes.
    pub fn for_code() -> Self {
        Page::map(PROT_READ_WRITE | PROT_EXEC, MAP_PRIVATE_ANON | MAP_JIT)
    }

    fn map(protection: c_int, flags: c_int) -> Self {
        let size = usize::try_from(sysconf(SC_PAGESIZE)).expect("the size of a page");
        // SAFETY: the system picks an address where nothing is.
        let start = unsafe { mmap(ptr::null_mut(), size, protection, flags, -1, 0) };
        assert!(start.addr() != usize::MAX, "macOS gave no page");
        Page { start, size }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: whoever has the page has it alone.
        let status = unsafe { munmap(self.start, self.size) };
        assert!(status == 0, "the page is still there");
    }
}
