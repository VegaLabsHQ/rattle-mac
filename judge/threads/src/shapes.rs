//! The programs of a few atomic accesses by a few threads. Each thread records a digit for what it reads.
//!
//! With the feature `swapped`, one thread makes two of its accesses in the other order. That is what the program would do if the
//! processor or the compiler had reordered them, so the test has to see it.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering, fence};

/// Whether one thread's accesses are in the wrong order.
const SWAPPED: bool = cfg!(feature = "swapped");

/// Lets time pass between two accesses in the wrong order, so that other threads get in between. A thread may stop for a while anywhere, so
/// this is the same program. Without it, four threads would have to meet within the nanoseconds between two accesses.
#[inline(always)]
fn linger() {
    for _ in 0..16 {
        std::hint::spin_loop();
    }
}

/// What no access may ever read: a value of which only some bytes have been written.
const TORN: u8 = 3;

/// An atomic of some width. A digit is in each of its bytes.
pub trait Word {
    fn load(&self, order: Ordering) -> u8;
    fn store(&self, digit: u8, order: Ordering);
    fn swap(&self, digit: u8, order: Ordering) -> u8;
    /// Gives what it found, which was replaced if it was `from`.
    fn exchange(&self, from: u8, to: u8, order: Ordering, failed: Ordering) -> u8;
    /// Adds the difference of two digits, and gives what was there.
    fn advance(&self, from: u8, to: u8, order: Ordering) -> u8;
}

macro_rules! words {
    ($($Atomic:ident, $Int:ident;)*) => {$(
        impl Word for $Atomic {
            #[inline(always)]
            fn load(&self, order: Ordering) -> u8 {
                digit_of(<$Atomic>::load(self, order) as u64, size_of::<$Int>())
            }

            #[inline(always)]
            fn store(&self, digit: u8, order: Ordering) {
                <$Atomic>::store(self, filled(digit) as $Int, order);
            }

            #[inline(always)]
            fn swap(&self, digit: u8, order: Ordering) -> u8 {
                digit_of(<$Atomic>::swap(self, filled(digit) as $Int, order) as u64, size_of::<$Int>())
            }

            #[inline(always)]
            fn exchange(&self, from: u8, to: u8, order: Ordering, failed: Ordering) -> u8 {
                match <$Atomic>::compare_exchange(self, filled(from) as $Int, filled(to) as $Int, order, failed) {
                    Ok(found) | Err(found) => digit_of(found as u64, size_of::<$Int>()),
                }
            }

            #[inline(always)]
            fn advance(&self, from: u8, to: u8, order: Ordering) -> u8 {
                let amount = (filled(to) as $Int).wrapping_sub(filled(from) as $Int);
                digit_of(<$Atomic>::fetch_add(self, amount, order) as u64, size_of::<$Int>())
            }
        }
    )*};
}

words! {
    AtomicU8, u8;
    AtomicU16, u16;
    AtomicU32, u32;
    AtomicU64, u64;
}

/// The number with a digit in each byte.
#[inline(always)]
fn filled(digit: u8) -> u64 {
    (digit as u64).wrapping_mul(0x0101_0101_0101_0101)
}

#[inline(always)]
fn digit_of(number: u64, size: usize) -> u8 {
    let digit = (number & 3) as u8;
    let mask = u64::MAX >> (64 - 8 * size as u32);
    if number == filled(digit) & mask { digit } else { TORN }
}

/// The orders that a program names for its accesses.
pub trait Order {
    const NAME: &'static str;
    const READ: Ordering;
    const WRITE: Ordering;
    const UPDATE: Ordering;
}

/// Acquire and release.
pub struct Paired;

impl Order for Paired {
    const NAME: &'static str = "acqrel";
    const READ: Ordering = Ordering::Acquire;
    const WRITE: Ordering = Ordering::Release;
    const UPDATE: Ordering = Ordering::AcqRel;
}

/// One order of all accesses.
pub struct Total;

impl Order for Total {
    const NAME: &'static str = "seqcst";
    const READ: Ordering = Ordering::SeqCst;
    const WRITE: Ordering = Ordering::SeqCst;
    const UPDATE: Ordering = Ordering::SeqCst;
}

/// How a program writes.
pub trait Put {
    const NAME: &'static str;

    /// Replaces `from`, which is there.
    fn put<W: Word, O: Order>(word: &W, from: u8, to: u8);

    /// Writes a digit where another thread may write too. If both digits are added up, what is there at last doesn't tell who
    /// came last. Then this gives the digit that was there before, and otherwise 0.
    fn contend<W: Word, O: Order>(word: &W, digit: u8) -> u8;
}

pub struct Store;

impl Put for Store {
    const NAME: &'static str = "store";

    #[inline(always)]
    fn put<W: Word, O: Order>(word: &W, _from: u8, to: u8) {
        word.store(to, O::WRITE);
    }

    #[inline(always)]
    fn contend<W: Word, O: Order>(word: &W, digit: u8) -> u8 {
        word.store(digit, O::WRITE);
        0
    }
}

pub struct Swap;

impl Put for Swap {
    const NAME: &'static str = "swap";

    #[inline(always)]
    fn put<W: Word, O: Order>(word: &W, _from: u8, to: u8) {
        word.swap(to, O::UPDATE);
    }

    #[inline(always)]
    fn contend<W: Word, O: Order>(word: &W, digit: u8) -> u8 {
        word.swap(digit, O::UPDATE);
        0
    }
}

pub struct Exchange;

impl Put for Exchange {
    const NAME: &'static str = "exchange";

    #[inline(always)]
    fn put<W: Word, O: Order>(word: &W, from: u8, to: u8) {
        word.exchange(from, to, O::UPDATE, O::READ);
    }

    #[inline(always)]
    fn contend<W: Word, O: Order>(word: &W, digit: u8) -> u8 {
        let mut seen = 0;
        loop {
            let found = word.exchange(seen, digit, O::UPDATE, O::READ);
            if found == seen {
                return 0;
            }
            seen = found;
        }
    }
}

pub struct Add;

impl Put for Add {
    const NAME: &'static str = "add";

    #[inline(always)]
    fn put<W: Word, O: Order>(word: &W, from: u8, to: u8) {
        word.advance(from, to, O::UPDATE);
    }

    #[inline(always)]
    fn contend<W: Word, O: Order>(word: &W, digit: u8) -> u8 {
        word.advance(0, digit, O::UPDATE)
    }
}

/// How a program reads, and how it takes a lock.
pub trait Get {
    const NAME: &'static str;

    fn get<W: Word, O: Order>(word: &W) -> u8;

    /// Tries once to put 1 in the place of 0, and tells whether it has.
    fn take<W: Word, O: Order>(word: &W) -> bool;
}

pub struct Load;

impl Get for Load {
    const NAME: &'static str = "load";

    #[inline(always)]
    fn get<W: Word, O: Order>(word: &W) -> u8 {
        word.load(O::READ)
    }

    /// No load can take a lock, so this one is taken by a swap.
    #[inline(always)]
    fn take<W: Word, O: Order>(word: &W) -> bool {
        word.swap(1, O::UPDATE) == 0
    }
}

/// A comparison that always fails, which is just a load.
pub struct Compare;

impl Get for Compare {
    const NAME: &'static str = "exchange";

    #[inline(always)]
    fn get<W: Word, O: Order>(word: &W) -> u8 {
        word.exchange(TORN, TORN, O::UPDATE, O::READ)
    }

    #[inline(always)]
    fn take<W: Word, O: Order>(word: &W) -> bool {
        word.exchange(0, 1, O::UPDATE, O::READ) == 0
    }
}

/// A sum with 0, which writes what it reads.
pub struct AddNothing;

impl Get for AddNothing {
    const NAME: &'static str = "add";

    #[inline(always)]
    fn get<W: Word, O: Order>(word: &W) -> u8 {
        word.advance(0, 0, O::UPDATE)
    }

    #[inline(always)]
    fn take<W: Word, O: Order>(word: &W) -> bool {
        word.advance(0, 1, O::UPDATE) == 0
    }
}

/// The variables of one instance of a program. All are 0 at first, and each is in a cache line of its own.
pub struct Variables<'a, W> {
    pub x: &'a W,
    pub y: &'a W,
    pub z: &'a W,
    /// The one that is read and written plainly
    pub plain: &'a UnsafeCell<u64>,
}

impl<W> Variables<'_, W> {
    /// The caller has to have ordered this after every write by another thread.
    #[inline(always)]
    unsafe fn read(&self) -> u8 {
        digit_of(unsafe { *self.plain.get() }, 8)
    }

    /// The caller has to have ordered this after every access by another thread.
    #[inline(always)]
    unsafe fn write(&self, digit: u8) {
        unsafe { *self.plain.get() = filled(digit) };
    }
}

/// Four digits, of which each thread gives its own. The rest are 0.
#[inline(always)]
fn digits(first: u8, second: u8, third: u8, fourth: u8) -> u8 {
    first | second << 2 | third << 4 | fourth << 6
}

/// A program.
pub trait Shape {
    const NAME: &'static str;
    const THREADS: usize;
    /// Whether it is another program with another way to read
    const GETS: bool = true;
    /// Whether it has no undefined behavior with acquire and release
    const PAIRED: bool = true;
    /// Whether it is another program with `SeqCst`
    const TOTAL: bool = true;

    /// What a thread does. It gives the digits that it has read.
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8;

    /// The digits that are in memory once all threads have ended: those of `x`, `y` and the plain variable.
    fn end(_x: u8, _y: u8, _plain: u8) -> u8 {
        0
    }
}

/// `x = 1; y = 1  ||  read y; read x`
pub struct MessagePassing;

impl Shape for MessagePassing {
    const NAME: &'static str = "message-passing";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 0 {
            let (first, second) = if SWAPPED { (it.y, it.x) } else { (it.x, it.y) };
            P::put::<W, O>(first, 0, 1);
            if SWAPPED {
                linger();
            }
            P::put::<W, O>(second, 0, 1);
            return 0;
        }
        let ready = G::get::<W, O>(it.y);
        let message = G::get::<W, O>(it.x);
        digits(ready, message, 0, 0)
    }
}

/// `plain = 1; y = 1  ||  if y == 1 { read plain }`
pub struct PlainMessage;

impl Shape for PlainMessage {
    const NAME: &'static str = "plain-message";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 0 {
            if SWAPPED {
                P::put::<W, O>(it.y, 0, 1);
                linger();
                unsafe { it.write(1) };
                return 0;
            }
            unsafe { it.write(1) };
            P::put::<W, O>(it.y, 0, 1);
            return 0;
        }
        let ready = G::get::<W, O>(it.y);
        let message = if ready == 1 { unsafe { it.read() } } else { 0 };
        digits(ready, message, 0, 0)
    }
}

/// `x = 1; read y  ||  y = 1; read x`
pub struct StoreBuffering;

impl Shape for StoreBuffering {
    const NAME: &'static str = "store-buffering";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 1 {
            P::put::<W, O>(it.y, 0, 1);
            return digits(0, G::get::<W, O>(it.x), 0, 0);
        }
        if SWAPPED {
            let other = G::get::<W, O>(it.y);
            linger();
            P::put::<W, O>(it.x, 0, 1);
            return digits(other, 0, 0, 0);
        }
        P::put::<W, O>(it.x, 0, 1);
        digits(G::get::<W, O>(it.y), 0, 0, 0)
    }
}

/// `x = 1; fence; read y  ||  y = 1; fence; read x`
pub struct Fences;

impl Shape for Fences {
    const NAME: &'static str = "fences";
    const THREADS: usize = 2;
    const TOTAL: bool = false;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 1 {
            P::put::<W, O>(it.y, 0, 1);
            fence(Ordering::SeqCst);
            return digits(0, G::get::<W, O>(it.x), 0, 0);
        }
        if SWAPPED {
            let other = G::get::<W, O>(it.y);
            fence(Ordering::SeqCst);
            linger();
            P::put::<W, O>(it.x, 0, 1);
            return digits(other, 0, 0, 0);
        }
        P::put::<W, O>(it.x, 0, 1);
        fence(Ordering::SeqCst);
        digits(G::get::<W, O>(it.y), 0, 0, 0)
    }
}

/// `read x; y = 1  ||  read y; x = 1`
pub struct LoadBuffering;

impl Shape for LoadBuffering {
    const NAME: &'static str = "load-buffering";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 1 {
            let other = G::get::<W, O>(it.y);
            P::put::<W, O>(it.x, 0, 1);
            return digits(0, other, 0, 0);
        }
        if SWAPPED {
            P::put::<W, O>(it.y, 0, 1);
            linger();
            return digits(G::get::<W, O>(it.x), 0, 0, 0);
        }
        let other = G::get::<W, O>(it.x);
        P::put::<W, O>(it.y, 0, 1);
        digits(other, 0, 0, 0)
    }
}

/// `x = 1  ||  y = 1  ||  read x; read y  ||  read y; read x`
pub struct IndependentReads;

impl Shape for IndependentReads {
    const NAME: &'static str = "independent-reads";
    const THREADS: usize = 4;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        match THREAD {
            0 => {
                P::put::<W, O>(it.x, 0, 1);
                0
            }
            1 => {
                P::put::<W, O>(it.y, 0, 1);
                0
            }
            2 if SWAPPED => {
                let second = G::get::<W, O>(it.y);
                linger();
                let first = G::get::<W, O>(it.x);
                digits(first, second, 0, 0)
            }
            2 => {
                let first = G::get::<W, O>(it.x);
                let second = G::get::<W, O>(it.y);
                digits(first, second, 0, 0)
            }
            _ => {
                let first = G::get::<W, O>(it.y);
                let second = G::get::<W, O>(it.x);
                digits(0, 0, first, second)
            }
        }
    }
}

/// `x = 1; y = 2  ||  y = 1; x = 2`
pub struct CrossedWrites;

impl Shape for CrossedWrites {
    const NAME: &'static str = "crossed-writes";
    const THREADS: usize = 2;
    const GETS: bool = false;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 1 {
            P::contend::<W, O>(it.y, 1);
            P::contend::<W, O>(it.x, 2);
            return 0;
        }
        if SWAPPED {
            let before_y = P::contend::<W, O>(it.y, 2);
            linger();
            let before_x = P::contend::<W, O>(it.x, 1);
            return digits(before_x, before_y, 0, 0);
        }
        let before_x = P::contend::<W, O>(it.x, 1);
        let before_y = P::contend::<W, O>(it.y, 2);
        digits(before_x, before_y, 0, 0)
    }

    fn end(x: u8, y: u8, _plain: u8) -> u8 {
        digits(0, 0, x, y)
    }
}

/// `x = 1  ||  read x; read x`
pub struct ReadCoherence;

impl Shape for ReadCoherence {
    const NAME: &'static str = "read-coherence";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 0 {
            P::put::<W, O>(it.x, 0, 1);
            return 0;
        }
        let one = G::get::<W, O>(it.x);
        if SWAPPED {
            linger();
        }
        let other = G::get::<W, O>(it.x);
        if SWAPPED { digits(other, one, 0, 0) } else { digits(one, other, 0, 0) }
    }
}

/// `x = 1; x = 2  ||  read x; read x`
pub struct WriteCoherence;

impl Shape for WriteCoherence {
    const NAME: &'static str = "write-coherence";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 0 {
            let (first, second) = if SWAPPED { (2, 1) } else { (1, 2) };
            P::put::<W, O>(it.x, 0, first);
            if SWAPPED {
                linger();
            }
            P::put::<W, O>(it.x, first, second);
            return 0;
        }
        let one = G::get::<W, O>(it.x);
        // Two reads at once would hardly ever have a write between them.
        if SWAPPED {
            linger();
        }
        let other = G::get::<W, O>(it.x);
        digits(one, other, 0, 0)
    }

    fn end(x: u8, _y: u8, _plain: u8) -> u8 {
        digits(0, 0, x, 0)
    }
}

/// `if x was 0 { plain += 1; x = 0 }  ||  the same`
///
/// Each thread tries once to take the lock.
pub struct Lock;

impl Shape for Lock {
    const NAME: &'static str = "lock";
    const THREADS: usize = 2;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if !G::take::<W, O>(it.x) {
            return 0;
        }
        let next = unsafe { it.read() } + 1;
        if SWAPPED && THREAD == 0 {
            P::put::<W, O>(it.x, 1, 0);
            linger();
            unsafe { it.write(next) };
        } else {
            unsafe { it.write(next) };
            P::put::<W, O>(it.x, 1, 0);
        }
        if THREAD == 0 { digits(next, 0, 0, 0) } else { digits(0, next, 0, 0) }
    }

    fn end(_x: u8, _y: u8, plain: u8) -> u8 {
        digits(0, 0, plain, 0)
    }
}

/// `x = 1; if y == 0 { plain += 1 }; x = 0  ||  the same with x and y swapped`
///
/// Only the order of `SeqCst` accesses to `x` and `y` keeps the plain accesses apart: each thread raises its flag, and goes in if the
/// other's is down.
pub struct Dekker;

impl Shape for Dekker {
    const NAME: &'static str = "dekker";
    const THREADS: usize = 2;
    const PAIRED: bool = false;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        let (own, other) = if THREAD == 0 { (it.x, it.y) } else { (it.y, it.x) };
        let is_free = if SWAPPED && THREAD == 0 {
            let is_free = G::get::<W, O>(other) == 0;
            linger();
            P::put::<W, O>(own, 0, 1);
            is_free
        } else {
            P::put::<W, O>(own, 0, 1);
            G::get::<W, O>(other) == 0
        };
        let mut next = 0;
        if is_free {
            next = unsafe { it.read() } + 1;
            unsafe { it.write(next) };
        }
        P::put::<W, O>(own, 1, 0);
        if THREAD == 0 { digits(next, 0, 0, 0) } else { digits(0, next, 0, 0) }
    }

    fn end(_x: u8, _y: u8, plain: u8) -> u8 {
        digits(0, 0, plain, 0)
    }
}

/// `x = 1, released; z = 1; read y  ||  update y to 1; read x, acquired`
///
/// The accesses to `y` and `z` are `SeqCst`. If the first thread reads `y` before the second one's update, the second has to read 1 from
/// `x`, which no `SeqCst` access has touched. The rules of C++20 and LLVM allow it to read 0.
pub struct OtherWords;

impl Shape for OtherWords {
    const NAME: &'static str = "other-words";
    const THREADS: usize = 2;
    const PAIRED: bool = false;

    #[inline(always)]
    fn play<const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(it: &Variables<'_, W>) -> u8 {
        if THREAD == 1 {
            it.y.swap(1, O::UPDATE);
            return digits(0, G::get::<W, Paired>(it.x), 0, 0);
        }
        if SWAPPED {
            let other = G::get::<W, O>(it.y);
            linger();
            it.x.store(1, Ordering::Release);
            P::put::<W, O>(it.z, 0, 1);
            return digits(other, 0, 0, 0);
        }
        it.x.store(1, Ordering::Release);
        P::put::<W, O>(it.z, 0, 1);
        digits(G::get::<W, O>(it.y), 0, 0, 0)
    }
}
