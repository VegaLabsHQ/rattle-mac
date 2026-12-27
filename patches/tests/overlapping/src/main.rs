//! Two `&mut` to one number, which only unsafe code can make. In the official semantics that is defined. LLVM is told nothing of the
//! references in this crate, so every build has to print what the official interpreter does.

#[inline(never)]
fn write_both(one: &mut u32, other: &mut u32) -> u32 {
    *one = 1;
    *other = 2;
    *one
}

#[inline(never)]
fn read_twice(one: &u32, other: &mut u32) -> u32 {
    let before = *one;
    *other += 5;
    before * 100 + *one
}

#[inline(never)]
fn add_first(all: &mut [u32], first: &u32) {
    for it in all {
        *it += *first;
    }
}

fn main() {
    let mut number = 7u32;
    let at = &raw mut number;
    let written = unsafe { write_both(&mut *at, &mut *at) };
    let read = unsafe { read_twice(&*at, &mut *at) };
    let mut numbers = [1u32, 10, 100, 1000, 10000, 100000, 1000000, 10000000];
    let first = &raw const numbers[0];
    unsafe { add_first(&mut numbers, &*first) };
    println!("{written} {read} {numbers:?}");
}
