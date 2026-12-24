//! A vector is aligned to its size wherever it is kept, also if no register is as large. The official programs hardly ever look at an
//! address, and an ARM64 processor does most loads at any. So this looks at the addresses. It prints the name of each place that has a
//! vector at a wrong one, and then `y`.

use std::cell::Cell;
use std::hint::black_box;
use std::mem::{align_of, size_of, transmute};
use std::simd::Simd;

type V16 = Simd<u32, 4>;
type V32 = Simd<u8, 32>;
type V64 = Simd<u64, 8>;
type V128 = Simd<f64, 16>;
type V512 = Simd<u64, 64>;

/// A field before a vector, so that the vector isn't where the struct is.
#[derive(Clone, Copy)]
struct Holder<T> {
    before: u8,
    vector: T,
    after: u8,
}

/// How far a vector is from an address that its size divides.
fn off<T>(vector: &T) -> usize {
    black_box(vector as *const T as usize) % size_of::<T>()
}

fn check(place: &str, offs: usize) {
    if offs != 0 {
        println!("{place}");
    }
}

/// A vector of these lanes, for places where only constants can be. `from_array` isn't a `const fn`.
macro_rules! lanes {
    ($lanes:expr) => {
        unsafe { transmute($lanes) }
    };
}

static BYTE: u8 = 1;
static SMALL: V16 = lanes!([1u32; 4]);
static MIDDLE: V32 = lanes!([2u8; 32]);
static LARGE: V64 = lanes!([3u64; 8]);
static ZEROS: [V64; 3] = [lanes!([0u64; 8]); 3];
static LARGEST: V512 = lanes!([4u64; 64]);
static HELD: Holder<V32> = Holder { before: 1, vector: lanes!([5u8; 32]), after: 2 };
static HELD_ZEROS: Holder<V128> = Holder { before: 0, vector: lanes!([0.0f64; 16]), after: 0 };

thread_local! {
    static LOCAL_BYTE: Cell<u8> = const { Cell::new(6) };
    static LOCAL: Cell<V64> = const { Cell::new(lanes!([7u64; 8])) };
    static LOCAL_HELD: Cell<Holder<V32>> = const { Cell::new(Holder { before: 0, vector: lanes!([8u8; 32]), after: 0 }) };
}

/// The frames have sizes that differ, so a stack that is only aligned to 16 bytes shows in one of them.
#[inline(never)]
fn on_stack<const EXTRA: usize>(depth: u8) -> usize {
    let extra = black_box([depth; EXTRA]);
    let (small, middle) = (black_box(V16::splat(u32::from(depth))), black_box(V32::splat(depth)));
    let byte = black_box(depth);
    let (large, larger) = (black_box(V64::splat(u64::from(depth))), black_box(V128::splat(f64::from(depth))));
    let largest = black_box(V512::splat(u64::from(depth)));
    let held = black_box(Holder { before: byte, vector: middle, after: extra[0] });
    let row = black_box([large; 3]);
    let here = off(&small) + off(&middle) + off(&large) + off(&larger) + off(&largest) + off(&held.vector) + off(&row[1]);
    let same = usize::from(held.before != depth || held.after != depth || row[2].to_array()[7] != u64::from(depth));
    here + same + if depth == 0 { 0 } else { on_stack::<EXTRA>(depth - 1) }
}

/// Vectors that are arguments and results, and those that a call goes over.
#[inline(never)]
fn passed(first: u8, middle: V32, large: V64, held: Holder<V64>) -> (V64, usize) {
    let sum = large + held.vector + V64::splat(u64::from(first) + u64::from(middle.to_array()[31]));
    let before = off(&middle) + off(&large) + off(&held.vector) + off(&sum);
    black_box(on_stack::<1>(1));
    (sum, before + off(&sum) + off(&large))
}

#[inline(never)]
fn generic<T: Copy>(vector: T) -> usize {
    let (pair, maybe) = ((black_box(1u8), vector), black_box(Some(vector)));
    let keeps = move || off(&vector);
    off(&vector) + off(&pair.1) + maybe.as_ref().map_or(1, off) + keeps()
}

fn everywhere() -> usize {
    let stack = on_stack::<1>(3) + on_stack::<17>(3) + on_stack::<40>(3) + on_stack::<100>(3);
    stack + LOCAL_BYTE.with(off) + LOCAL.with(off) + LOCAL_HELD.with(|held| black_box(held as *const _ as usize) % align_of::<V32>())
}

fn main() {
    let layouts = [
        (size_of::<V32>(), align_of::<V32>(), 32),
        (size_of::<V64>(), align_of::<V64>(), 64),
        (size_of::<V128>(), align_of::<V128>(), 128),
        (size_of::<V512>(), align_of::<V512>(), 512),
        (size_of::<Holder<V32>>() / 3, align_of::<Holder<V32>>(), 32),
        (size_of::<Holder<V64>>() / 3, align_of::<Holder<V64>>(), 64),
    ];
    check("layouts", layouts.iter().filter(|(size, align, wanted)| size != wanted || align != wanted).count());
    check("stack", on_stack::<1>(5) + on_stack::<16>(5) + on_stack::<33>(5) + on_stack::<65>(5));
    let statics = off(&BYTE) + off(&SMALL) + off(&MIDDLE) + off(&LARGE) + off(&ZEROS[1]) + off(&LARGEST);
    check("statics", statics + off(&HELD.vector) + off(&HELD_ZEROS.vector));
    let held = Holder { before: 1, vector: LARGE, after: 2 };
    let (sum, offs) = passed(1, MIDDLE, LARGE, held);
    check("arguments", offs + off(&sum) + usize::from(sum.to_array() != [9; 8]));
    check("generic", generic(SMALL) + generic(MIDDLE) + generic(LARGE) + generic(LARGEST));
    check("heap", off(&*Box::new(LARGE)) + off(&*Box::new(LARGEST)) + off(&vec![MIDDLE; 5][3]));
    check("main thread", everywhere());
    check("another thread", std::thread::spawn(everywhere).join().unwrap_or(1));
    println!("y");
}
