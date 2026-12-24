//! Fails five calls below `main`, or computes in the same five functions for some seconds.
//! usage: crash_deep fail
//!        crash_deep compute SECONDS

use std::time::{Duration, Instant};

struct World {
    heights: Vec<u32>,
}

trait Step {
    fn third(&self, at: usize) -> u32;
}

impl Step for World {
    #[inline(never)]
    fn third(&self, at: usize) -> u32 {
        self.fourth(at).wrapping_mul(3)
    }
}

impl World {
    #[inline(never)]
    fn fourth(&self, at: usize) -> u32 {
        fifth(&self.heights, at) ^ 4
    }
}

/// Fails if there is no height at this place.
#[inline(never)]
fn fifth(heights: &[u32], at: usize) -> u32 {
    let mut sum = heights[at];
    for height in heights {
        sum = sum.rotate_left(5) ^ *height;
    }
    sum
}

#[inline(never)]
fn second(step: &dyn Step, at: usize) -> u32 {
    step.third(at).wrapping_add(2)
}

#[inline(never)]
fn first(world: &World, at: usize) -> u32 {
    second(world, at) ^ 1
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let what = arguments.next().unwrap_or_default();
    let world = World { heights: (0..1000).collect() };
    if what == "fail" {
        println!("{}", first(&world, 1000));
        return;
    }
    let seconds = arguments.next().unwrap_or_default().parse::<u64>().unwrap_or(5);
    let (start, mut sum) = (Instant::now(), 0u32);
    while start.elapsed() < Duration::from_secs(seconds) {
        for at in 0..1000 {
            sum ^= first(&world, at);
        }
    }
    println!("{sum}");
}
