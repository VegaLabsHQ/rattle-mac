//! How much memory a program that translates may have.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fs::File;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread::LocalKey;

/// The most that a program with this library in it may have allocated at one time. The largest program there is,
/// the compiler itself, takes 3 GB. Without a limit, two translators that a test had broken on purpose took 73 GB
/// together, and macOS crashed. Tests run many translators at once, of small programs and without optimization,
/// so there each may have less: one for each core of a computer with 15 stays below its 24 GB.
const MAX_BYTES: usize = if cfg!(debug_assertions) {
    1 << 30
} else {
    8 << 30
};

/// How much a thread allocates or gives back before the others see it. If they saw each allocation, they would wait
/// for each other so often that a translation took three times as long.
const STEP: usize = 1 << 20;

const REFUSED: &[u8] = b"error: the translation takes more memory than it may have (MAX_BYTES in translate/src/memory.rs)\n";

thread_local! {
    static OWN: Cell<isize> = const { Cell::new(0) };
}

#[global_allocator]
static MEMORY: Limited = Limited::new(MAX_BYTES, STEP, &OWN);

/// The system's allocator, up to a limit. Past it there is no memory, which ends the program unless whoever asked
/// can do without. Stacks aren't counted.
struct Limited {
    limit: usize,
    step: usize,
    /// What all threads have allocated, but for less than a step of each.
    used: AtomicIsize,
    /// What this thread has allocated since it last added that to the others'. It's negative if it gave back more.
    own: &'static LocalKey<Cell<isize>>,
}

impl Limited {
    const fn new(limit: usize, step: usize, own: &'static LocalKey<Cell<isize>>) -> Self {
        let used = AtomicIsize::new(0);
        Limited {
            limit,
            step,
            used,
            own,
        }
    }

    /// Counts this many bytes more, unless there is no room for them.
    fn take(&self, bytes: usize) -> bool {
        // No layout is larger than an `isize` can say.
        let own = self.own.get().saturating_add(bytes as isize);
        if own.unsigned_abs() >= self.step {
            // No other memory depends on this count.
            let before = self.used.fetch_add(own, Ordering::Relaxed);
            if before.saturating_add(own) > self.limit as isize {
                self.used.fetch_sub(own, Ordering::Relaxed);
                return false;
            }
            self.own.set(0);
        } else {
            self.own.set(own);
        }
        true
    }

    /// Counts this many bytes less.
    fn give(&self, bytes: usize) {
        let own = self.own.get() - bytes as isize;
        let is_step = own.unsigned_abs() >= self.step;
        if is_step {
            self.used.fetch_add(own, Ordering::Relaxed);
        }
        self.own.set(if is_step { 0 } else { own });
    }

    /// Counts this many bytes more and allocates them, unless there is no room for them.
    fn allocate(&self, bytes: usize, allocate: impl FnOnce() -> *mut u8) -> *mut u8 {
        if self.take(bytes) {
            let place = allocate();
            if place.is_null() {
                self.give(bytes);
            }
            return place;
        }
        // The tests of this file are refused on purpose.
        if !cfg!(test) {
            // This may not allocate, as most ways to print do.
            // SAFETY: standard error is open for as long as the program runs, and isn't closed here.
            let mut errors = ManuallyDrop::new(unsafe { File::from_raw_fd(2) });
            // If it can't be written, there is nobody to tell.
            let _ = errors.write_all(REFUSED);
        }
        null_mut()
    }
}

// SAFETY: all memory comes from the system's allocator and goes back to it, with the layouts that the caller gave.
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller promises what the system's allocator needs. This holds for all four.
        self.allocate(layout.size(), || unsafe { System.alloc(layout) })
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        self.allocate(layout.size(), || unsafe { System.alloc_zeroed(layout) })
    }

    unsafe fn dealloc(&self, place: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(place, layout) };
        self.give(layout.size());
    }

    unsafe fn realloc(&self, place: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as above.
        let resize = || unsafe { System.realloc(place, layout, size) };
        if size > layout.size() {
            return self.allocate(size - layout.size(), resize);
        }
        let resized = resize();
        if !resized.is_null() {
            self.give(layout.size() - size);
        }
        resized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).unwrap()
    }

    thread_local! {
        static OWN: Cell<isize> = const { Cell::new(0) };
    }

    fn used(memory: &Limited) -> isize {
        memory.used.load(Ordering::Relaxed)
    }

    #[test]
    fn no_more_than_the_limit_is_allocated() {
        let memory = &Limited::new(1000, 1, &OWN);
        // SAFETY: each place is given back once, with its layout.
        unsafe {
            let first = memory.alloc(layout(600));
            assert!(!first.is_null());
            assert!(memory.alloc(layout(401)).is_null());
            assert!(memory.alloc_zeroed(layout(401)).is_null());
            assert_eq!(used(memory), 600);
            let second = memory.alloc_zeroed(layout(400));
            assert!(!second.is_null());
            assert_eq!(used(memory), 1000);
            memory.dealloc(first, layout(600));
            assert_eq!(used(memory), 400);
            memory.dealloc(second, layout(400));
        }
        assert_eq!(used(memory), 0);
    }

    #[test]
    fn what_grows_or_shrinks_is_counted_by_its_new_size() {
        let memory = &Limited::new(1000, 1, &OWN);
        // SAFETY: each place is resized or given back once, with its layout. One that couldn't be resized is still
        // there.
        unsafe {
            let place = memory.alloc(layout(600));
            place.write_bytes(7, 600);
            assert!(memory.realloc(place, layout(600), 1001).is_null());
            assert_eq!(used(memory), 600);
            let place = memory.realloc(place, layout(600), 1000);
            assert_eq!((*place, *place.add(599)), (7, 7));
            assert_eq!(used(memory), 1000);
            let place = memory.realloc(place, layout(1000), 100);
            assert_eq!((*place, used(memory)), (7, 100));
            memory.dealloc(place, layout(100));
        }
        assert_eq!(used(memory), 0);
    }

    /// Each thread allocates 90 bytes, and then 10 more, which is a step.
    #[test]
    fn threads_count_together_once_each_has_a_step() {
        let memory = &Limited::new(300, 100, &OWN);
        let run = |_| {
            // SAFETY: each place is given back once, with its layout, when the threads have ended.
            unsafe {
                let first = memory.alloc(layout(90));
                let second = memory.alloc(layout(10));
                let fits = !second.is_null();
                (first as usize, second as usize, fits)
            }
        };
        let results: Vec<_> = (0..4)
            .map(|number| std::thread::scope(|it| it.spawn(move || run(number)).join().unwrap()))
            .collect();
        let fit: Vec<bool> = results.iter().map(|(_, _, fits)| *fits).collect();
        assert_eq!(fit, [true, true, true, false]);
        assert_eq!(used(memory), 300);
        for (first, second, fits) in results {
            // SAFETY: as above.
            unsafe {
                memory.dealloc(first as *mut u8, layout(90));
                if fits {
                    memory.dealloc(second as *mut u8, layout(10));
                }
            }
        }
        // The thread that was refused never added its 90 bytes, but they were given back here.
        assert_eq!(used(memory) + OWN.get(), -90);
    }

    /// The system would allow this much, as long as nobody writes to it. So this takes no memory even if the limit
    /// is broken.
    #[test]
    fn this_program_has_the_limit() {
        let too_much = MAX_BYTES + 1;
        assert!(Vec::<u8>::new().try_reserve_exact(too_much).is_err());
        // SAFETY: the place is given back with its layout, and not used.
        unsafe {
            let place = System.alloc(layout(too_much));
            assert!(!place.is_null(), "the system has a limit of its own");
            System.dealloc(place, layout(too_much));
        }
    }
}
