//! Starts and ends very many threads, and prints from time to time what the process has, with all of them and with none.
//! usage: churn STARTS SECONDS_BETWEEN_LINES
//!
//! At most 64 threads run at once. They are started in each of the ways that the library has: joined, in a scope, and left to end on
//! their own. Each does a little work that is checked, so a thread that never ran, or ran twice, is found.

mod usage;

use std::sync::{Arc, Barrier};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const AT_ONCE: u64 = 64;

/// How many samples there are at least, however short the run is.
const SAMPLES: u64 = 200;

fn joined(first: u64) -> u64 {
    let threads: Vec<_> = (0..AT_ONCE).map(|index| thread::spawn(move || Box::new(first + index))).collect();
    threads.into_iter().map(|it| *it.join().expect("it doesn't panic")).sum()
}

fn scoped(first: u64) -> u64 {
    let sum = AtomicU64::new(0);
    thread::scope(|scope| {
        for index in 0..AT_ONCE {
            let sum = &sum;
            scope.spawn(move || sum.fetch_add(first + index, Ordering::Relaxed));
        }
    });
    sum.into_inner()
}

/// Has all threads run at once, each with some memory of its own, and gives how much the process then has.
fn held(first: u64) -> (u64, i64) {
    let (start, end) = (Barrier::new(AT_ONCE as usize + 1), Barrier::new(AT_ONCE as usize + 1));
    let sum = AtomicU64::new(0);
    let mut busy = 0;
    thread::scope(|scope| {
        for index in 0..AT_ONCE {
            let (start, end, sum) = (&start, &end, &sum);
            scope.spawn(move || {
                let own = vec![(first + index) as u8; 1 << 16];
                start.wait();
                end.wait();
                sum.fetch_add(first + index + own[index as usize] as u64 - (first + index) as u8 as u64, Ordering::Relaxed);
            });
        }
        start.wait();
        busy = usage::footprint();
        end.wait();
    });
    (sum.into_inner(), busy)
}

/// Drops each handle at once, so nobody waits but for the counts.
fn detached(first: u64) -> u64 {
    let shared = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
    for index in 0..AT_ONCE {
        let own = Arc::clone(&shared);
        drop(thread::spawn(move || {
            own.0.fetch_add(first + index, Ordering::Relaxed);
            own.1.fetch_add(1, Ordering::Release);
        }));
    }
    while shared.1.load(Ordering::Acquire) < AT_ONCE {
        thread::yield_now();
    }
    // The last to drop its share frees it. Then all have ended but for what the library does after them.
    while Arc::strong_count(&shared) > 1 {
        thread::yield_now();
    }
    shared.0.load(Ordering::Acquire)
}

fn main() {
    let words: Vec<String> = std::env::args().collect();
    let number = |index: usize| words.get(index).and_then(|word| word.parse::<u64>().ok()).expect("usage: churn STARTS SECONDS_BETWEEN_LINES");
    let (starts, between) = (number(1), Duration::from_secs(number(2)));
    let begin = Instant::now();
    let (mut done, mut sampled, mut last) = (0u64, 0u64, begin);
    while done < starts {
        let is_sample = (done + AT_ONCE) * SAMPLES / starts > sampled || last.elapsed() >= between;
        let (sum, busy) = match done / AT_ONCE % 3 {
            _ if is_sample => held(done),
            0 => (joined(done), 0),
            1 => (scoped(done), 0),
            _ => (detached(done), 0),
        };
        let expected = AT_ONCE * done + AT_ONCE * (AT_ONCE - 1) / 2;
        assert!(sum == expected, "after {done} threads, 64 more gave {sum} and not {expected}");
        done += AT_ONCE;
        if is_sample {
            sampled = done * SAMPLES / starts;
            last = Instant::now();
            usage::wait_for_others();
            usage::print(begin.elapsed().as_secs(), done, busy);
        }
    }
    println!("done {done}");
}
