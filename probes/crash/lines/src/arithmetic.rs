//! Operators that overflow, or that divide by zero.

use crate::Given;

/// Runs the check with this name, if it is one of these.
pub fn run(name: &str, given: &Given) -> Option<u32> {
    let (small, wide) = (given.two as u8, given.two as u64);
    let (signed, long) = (given.two as i32, given.two as i64);
    Some(match name {
        "add_u8" => add_u8(small + 252, small),
        "add_i32" => add_i32(i32::MAX, signed),
        "add_usize" => add_usize(&given.all, given.two),
        "add_i64" => add_i64(long),
        "add_assign" => add_assign(&given.all),
        "add_of_three" => add_of_three(signed, i32::MAX - 3),
        "sub_u32" => sub_u32(signed as u32),
        "sub_i64" => sub_i64(long),
        "sub_usize" => sub_usize(&given.all),
        "sub_assign" => sub_assign(small),
        "mul_u16" => mul_u16(small),
        "mul_i32" => mul_i32(signed),
        "mul_u64" => mul_u64(wide),
        "mul_i64" => mul_i64(long),
        "mul_in_closure" => mul_in_closure(signed as u32),
        "div_u32" => div_u32(signed as u32),
        "div_i32_overflow" => div_i32_overflow(signed),
        "div_assign" => div_assign(wide),
        "rem_u8" => rem_u8(small),
        "rem_i64" => rem_i64(long),
        "shl_u32" => shl_u32(signed as u32),
        "shl_u8" => shl_u8(small),
        "shr_i64" => shr_i64(long),
        "shr_assign" => shr_assign(wide),
        "neg_i32" => neg_i32(signed),
        "add_u128" => add_u128(wide),
        "mul_i128" => mul_i128(long),
        _ => return None,
    })
}

fn add_u8(a: u8, b: u8) -> u32 {
    u32::from(a + b) // FAILS add_u8
}

#[inline(never)]
fn add_i32(a: i32, b: i32) -> u32 {
    let less = b - 1;
    let sum = a + less; // FAILS add_i32
    (sum - less) as u32
}

#[inline(never)]
fn add_usize(all: &[u32], two: usize) -> u32 {
    let last = usize::MAX - two;
    all[
        last + all.len() // FAILS add_usize
    ]
}

fn add_i64(a: i64) -> u32 {
    let most = i64::MAX - 1;
    (most + a) as u32 // FAILS add_i64
}

#[inline(never)]
fn add_assign(all: &[u32]) -> u32 {
    let mut sum = u32::MAX - 4;
    for each in all {
        sum += each; // FAILS add_assign
    }
    sum
}

#[inline(never)]
fn add_of_three(a: i32, b: i32) -> u32 {
    // The place of an operator is where its left operand starts.
    let sum = a // FAILS add_of_three
        + b
        + a;
    sum as u32
}

#[inline(never)]
fn sub_u32(a: u32) -> u32 {
    let more = a - 2;
    more - a // FAILS sub_u32
}

fn sub_i64(a: i64) -> u32 {
    let least = i64::MIN + 1;
    (least - a) as u32 // FAILS sub_i64
}

#[inline(never)]
fn sub_usize(all: &[u32]) -> u32 {
    let none = &all[..0];
    all[none.len() - 1] // FAILS sub_usize
}

fn sub_assign(a: u8) -> u32 {
    let mut left = a - 1;
    left -= a; // FAILS sub_assign
    u32::from(left)
}

fn mul_u16(a: u8) -> u32 {
    let large = u16::from(a) * 200;
    u32::from(large * large) // FAILS mul_u16
}

#[inline(never)]
fn mul_i32(a: i32) -> u32 {
    let mut product = a;
    loop {
        product = product * a; // FAILS mul_i32
        if product == 0 {
            return 0;
        }
    }
}

fn mul_u64(a: u64) -> u32 {
    let half = u64::MAX / a + 1;
    (half * a) as u32 // FAILS mul_u64
}

fn mul_i64(a: i64) -> u32 {
    let half = i64::MIN / a - 1;
    (half * a) as u32 // FAILS mul_i64
}

#[inline(never)]
fn mul_in_closure(a: u32) -> u32 {
    let by_much = |it: u32| {
        let much = 1 << 31;
        it * much // FAILS mul_in_closure
    };
    by_much(a)
}

#[inline(never)]
fn div_u32(a: u32) -> u32 {
    a / (a - 2) // FAILS div_u32
}

#[inline(never)]
fn div_i32_overflow(a: i32) -> u32 {
    let least = i32::MIN;
    let minus = 1 - a;
    (least / minus) as u32 // FAILS div_i32_overflow
}

fn div_assign(a: u64) -> u32 {
    let mut left = a;
    left /= a - 2; // FAILS div_assign
    left as u32
}

fn rem_u8(a: u8) -> u32 {
    let none = a & 1;
    u32::from(a % none) // FAILS rem_u8
}

#[inline(never)]
fn rem_i64(a: i64) -> u32 {
    let minus = 1 - a;
    (i64::MIN % minus) as u32 // FAILS rem_i64
}

fn shl_u32(a: u32) -> u32 {
    let width = a * 16;
    a << width // FAILS shl_u32
}

#[inline(never)]
fn shl_u8(a: u8) -> u32 {
    let once = a << 1;
    let far = a << (once * 2); // FAILS shl_u8
    u32::from(far)
}

fn shr_i64(a: i64) -> u32 {
    let minus = 1 - a;
    (a >> minus) as u32 // FAILS shr_i64
}

#[inline(never)]
fn shr_assign(a: u64) -> u32 {
    let mut left = a;
    left >>= a << 5; // FAILS shr_assign
    left as u32
}

#[inline(never)]
fn neg_i32(a: i32) -> u32 {
    let least = i32::MIN + (a - 2);
    let more = -least; // FAILS neg_i32
    more as u32
}

// The operators of the largest integers are functions of the library, which aren't told who calls them.

#[inline(never)]
fn add_u128(a: u64) -> u32 {
    let most = u128::MAX - 1;
    (most + u128::from(a)) as u32 // UNKNOWN add_u128
}

#[inline(never)]
fn mul_i128(a: i64) -> u32 {
    let half = i128::MIN / i128::from(a) - 1;
    (half * i128::from(a)) as u32 // UNKNOWN mul_i128
}
