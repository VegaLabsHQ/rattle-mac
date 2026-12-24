//! Uses the heap in every way that an allocator has, and shares memory between threads. No sanitizer may report it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;

/// It asks for more than `malloc` aligns to.
#[repr(align(256))]
#[derive(Clone, Copy)]
struct Aligned([u8; 256]);

/// Blocks that grow, shrink and start as zeros, of small and of large sizes.
fn use_the_heap() -> usize {
    let mut sum = 0;
    for size in [0, 1, 15, 16, 17, 4096, 300_000, 5_000_000] {
        let zeros = vec![0u8; size];
        sum += zeros.iter().filter(|byte| **byte != 0).count();
        let mut grown: Vec<u32> = Vec::new();
        for number in 0..size.min(10_000) {
            grown.push(number as u32);
        }
        grown.truncate(size / 3);
        grown.shrink_to_fit();
        sum += grown.len();
    }
    let mut aligned = Vec::new();
    for number in 0..20 {
        aligned.push(Aligned([number; 256]));
    }
    sum + aligned.iter().filter(|it| (*it as *const Aligned as usize) % 256 == 0).count()
}

/// Threads that take turns with a lock, count without one, and send what they have made.
fn use_threads() -> u64 {
    let (total, count) = (Arc::new(Mutex::new(0u64)), Arc::new(AtomicU32::new(0)));
    let (sender, receiver) = channel();
    let threads: Vec<_> = (0..4u64)
        .map(|number| {
            let (total, count, sender) = (total.clone(), count.clone(), sender.clone());
            thread::spawn(move || {
                for _ in 0..100 {
                    *total.lock().unwrap() += number;
                    count.fetch_add(1, Ordering::Relaxed);
                }
                sender.send(vec![number; 10]).unwrap();
            })
        })
        .collect();
    drop(sender);
    let sent: u64 = receiver.iter().map(|own: Vec<u64>| own.iter().sum::<u64>()).sum();
    for thread in threads {
        thread.join().unwrap();
    }
    let total = *total.lock().unwrap();
    total + sent + u64::from(count.load(Ordering::Relaxed))
}

fn main() {
    println!("the heap: {}", use_the_heap());
    println!("threads: {}", use_threads());
}
