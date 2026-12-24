//! A crate of about 2,000 lines, to measure how long it takes to prove it again after an edit. `judge/sample/gen.ts` wrote the
//! modules `part_0` to `part_3`, which have no contracts. Their theorem says that they do nothing undefined.

pub mod limits;
pub mod part_0;
pub mod part_1;
pub mod part_2;
pub mod part_3;

/// The judge changes the number here.
pub fn edited(seed: u64) -> u64 {
    let own_step: u64 = 3;
    let mut sum = seed;
    for index in 0..own_step {
        sum = sum.wrapping_mul(31).wrapping_add(index);
    }
    sum
}

/// Uses all that this crate has.
pub fn run(seed: u64) -> u64 {
    let mut sum = edited(seed);
    sum = sum.rotate_left(1) ^ part_0::run(seed);
    sum = sum.rotate_left(1) ^ part_1::run(seed);
    sum = sum.rotate_left(1) ^ part_2::run(seed);
    sum = sum.rotate_left(1) ^ part_3::run(seed);
    sum = sum.rotate_left(1) ^ u64::from(limits::clamped(seed as u32, 1000));
    match limits::end_of(seed as usize, 16, 4096) {
        Some(end) => sum ^ end as u64,
        None => sum,
    }
}
