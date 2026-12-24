//! What this process has now, from `parts/usage.c`.

unsafe extern "C" {
    fn judge_footprint() -> i64;
    fn judge_open_files() -> i64;
    fn judge_threads() -> i64;
    fn judge_allocated() -> i64;
    fn judge_ports() -> i64;
    fn judge_regions() -> i64;
}

/// How much memory it has, in bytes.
pub fn footprint() -> i64 {
    unsafe { judge_footprint() }
}

/// Prints a line `usage SECONDS DONE BUSY IDLE FILES THREADS ALLOCATED PORTS REGIONS`. The caller knows how much memory it had when
/// it was busy. All else is what it has now.
pub fn print(seconds: u64, done: u64, busy: i64) {
    let idle = footprint();
    let (files, threads, allocated, ports, regions) =
        unsafe { (judge_open_files(), judge_threads(), judge_allocated(), judge_ports(), judge_regions()) };
    println!("usage {seconds} {done} {busy} {idle} {files} {threads} {allocated} {ports} {regions}");
}

/// Waits until every other thread has ended. A thread that nobody joins takes a moment longer than its work.
#[allow(dead_code)]
pub fn wait_for_others() {
    while unsafe { judge_threads() } > 1 {
        std::thread::yield_now();
    }
}
