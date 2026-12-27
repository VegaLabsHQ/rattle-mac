//! Plain data that only `SeqCst` accesses to other words order, as MIR has it.
//! usage: pipe ROUNDS
//!
//! One thread writes plain data, then a word, and says so through a pipe. The other hears that, reads another word, and then the data.
//! In MIR a pipe orders nothing, but a `SeqCst` read learns of all that was done before earlier `SeqCst` writes, wherever those were.
//! By LLVM's rules the two threads race. The program prints how many slots it read and how many of those were stale.
//!
//! No run can show that the order of the words is missing, since the kernel orders the pipe's two ends on any processor. What this is
//! for is the model, which shows that MIR has such programs.
//!
//! With the feature `model`, a sleep is in the place of the pipe, since the official interpreter has none.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

/// The order of all accesses to the words. The model also shows that a weaker one is a data race.
const WRITES: Ordering = if cfg!(feature = "paired") { Ordering::Release } else { Ordering::SeqCst };
const READS: Ordering = if cfg!(feature = "paired") { Ordering::Acquire } else { Ordering::SeqCst };

const SLOTS: usize = if cfg!(feature = "model") { 4 } else { 64 };

#[repr(align(128))]
struct Line<T>(T);

struct Shared {
    slots: [Line<UnsafeCell<u64>>; SLOTS],
    /// Only the writer of the data writes this one, and only the reader writes the other.
    written: Line<AtomicU64>,
    read: Line<AtomicU64>,
}

unsafe impl Sync for Shared {}

impl Shared {
    fn new() -> Self {
        Shared {
            slots: std::array::from_fn(|_| Line(UnsafeCell::new(0))),
            written: Line(AtomicU64::new(0)),
            read: Line(AtomicU64::new(0)),
        }
    }

    /// The slots in another sequence for each round.
    fn slot(&self, round: u64, index: usize) -> *mut u64 {
        self.slots[(index * (2 * round as usize + 1) + round as usize) % SLOTS].0.get()
    }

    fn write(&self, round: u64) {
        for index in 0..SLOTS {
            unsafe { *self.slot(round, index) = round };
        }
    }

    fn count_stale(&self, round: u64) -> u64 {
        (0..SLOTS).filter(|&index| unsafe { *self.slot(round, SLOTS - 1 - index) } != round).count() as u64
    }
}

#[cfg(not(feature = "model"))]
fn run() {
    use std::io::{Read, Write};

    let rounds: u64 = std::env::args().nth(1).and_then(|word| word.parse().ok()).expect("usage: pipe ROUNDS");
    let shared = Shared::new();
    let (mut hears_writes, mut tells_writes) = std::io::pipe().expect("a pipe");
    let (mut hears_reads, mut tells_reads) = std::io::pipe().expect("a pipe");
    let stale = thread::scope(|scope| {
        let shared = &shared;
        scope.spawn(move || {
            let mut byte = [0u8];
            for round in 1..=rounds {
                if cfg!(feature = "swapped") {
                    // It writes only after the other has read. If it wrote right after telling, the other would nearly always wake up
                    // too late to find anything stale.
                    tells_writes.write_all(&byte).expect("the pipe is open");
                    hears_reads.read_exact(&mut byte).expect("the pipe is open");
                    shared.write(round);
                    shared.written.0.store(round, WRITES);
                } else {
                    shared.write(round);
                    shared.written.0.store(round, WRITES);
                    tells_writes.write_all(&byte).expect("the pipe is open");
                    hears_reads.read_exact(&mut byte).expect("the pipe is open");
                }
                shared.written.0.load(READS);
            }
        });
        let reader = scope.spawn(move || {
            let (mut byte, mut stale) = ([0u8], 0);
            for round in 1..=rounds {
                hears_writes.read_exact(&mut byte).expect("the pipe is open");
                shared.read.0.load(READS);
                stale += shared.count_stale(round);
                shared.read.0.store(round, WRITES);
                tells_reads.write_all(&byte).expect("the pipe is open");
            }
            stale
        });
        reader.join().expect("it doesn't panic")
    });
    println!("{} {stale}", rounds * SLOTS as u64);
}

#[cfg(feature = "model")]
fn run() {
    use std::time::Duration;

    let shared = Shared::new();
    let stale = thread::scope(|scope| {
        let shared = &shared;
        scope.spawn(move || {
            // Both threads run by then, so nothing that starts them comes after this and orders them.
            thread::sleep(Duration::from_millis(5));
            shared.write(1);
            shared.written.0.store(1, WRITES);
        });
        let reader = scope.spawn(move || {
            thread::sleep(Duration::from_millis(10));
            shared.read.0.load(READS);
            shared.count_stale(1)
        });
        reader.join().expect("it doesn't panic")
    });
    println!("{SLOTS} {stale}");
}

fn main() {
    run();
}
