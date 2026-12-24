//! A function for each atomic operation, width and order, so that `atomics.ts` can read what it became. Each has one operation, and its name
//! says which: `OPERATION_WIDTH_ORDER`. Those of `unused` drop what an update found.

use std::hint::black_box;
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering, fence};

macro_rules! operations {
    ($($module:ident, $Atomic:ident, $Int:ident;)*) => {$(
        mod $module {
            use super::*;

            operations!(@order acqrel, $Atomic, $Int, Ordering::Acquire, Ordering::Release, Ordering::AcqRel);
            operations!(@order seqcst, $Atomic, $Int, Ordering::SeqCst, Ordering::SeqCst, Ordering::SeqCst);
        }
    )*};
    (@order $order:ident, $Atomic:ident, $Int:ident, $read:expr, $write:expr, $update:expr) => {
        pub mod $order {
            use super::*;

            #[inline(never)]
            pub fn load(word: &$Atomic) -> $Int {
                word.load($read)
            }

            #[inline(never)]
            pub fn store(word: &$Atomic, value: $Int) {
                word.store(value, $write);
            }

            #[inline(never)]
            pub fn swap(word: &$Atomic, value: $Int) -> $Int {
                word.swap(value, $update)
            }

            #[inline(never)]
            pub fn exchange(word: &$Atomic, value: $Int) -> $Int {
                match word.compare_exchange(value, 7, $update, $read) {
                    Ok(found) | Err(found) => found,
                }
            }

            #[inline(never)]
            pub fn add(word: &$Atomic, value: $Int) -> $Int {
                word.fetch_add(value, $update)
            }

            #[inline(never)]
            pub fn unused_swap(word: &$Atomic, value: $Int) {
                word.swap(value, $update);
            }

            #[inline(never)]
            pub fn unused_exchange(word: &$Atomic, value: $Int) {
                let _ = word.compare_exchange(value, 7, $update, $read);
            }

            #[inline(never)]
            pub fn unused_add(word: &$Atomic, value: $Int) {
                word.fetch_add(value, $update);
            }

            pub fn call_all() {
                let word = black_box($Atomic::new(1));
                store(&word, load(&word) ^ 5);
                let value = swap(&word, 3) ^ exchange(&word, 3) ^ add(&word, 2);
                unused_swap(&word, value);
                unused_exchange(&word, value);
                unused_add(&word, value);
                black_box(&word);
            }
        }
    };
}

operations! {
    u8, AtomicU8, u8;
    u16, AtomicU16, u16;
    u32, AtomicU32, u32;
    u64, AtomicU64, u64;
}

/// Writes one word and reads another, with a fence between them.
#[inline(never)]
pub fn fenced(one: &AtomicU32, other: &AtomicU32) -> u32 {
    one.store(1, Ordering::Release);
    fence(Ordering::SeqCst);
    other.load(Ordering::Acquire)
}

fn main() {
    u8::acqrel::call_all();
    u8::seqcst::call_all();
    u16::acqrel::call_all();
    u16::seqcst::call_all();
    u32::acqrel::call_all();
    u32::seqcst::call_all();
    u64::acqrel::call_all();
    u64::seqcst::call_all();
    let (one, other) = black_box((AtomicU32::new(0), AtomicU32::new(0)));
    println!("{}", fenced(&one, &other));
}
