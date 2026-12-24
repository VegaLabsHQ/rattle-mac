//! Splits work among threads, and gives the same bits for any number of them. rustc builds this too.
//! usage: split PASSES
//!
//! The work is always cut into 64 parts, which threads take as they come. Their results are put together in the order of the parts, so
//! nothing depends on who did which. It prints a line `NAME THREADS NANOSECONDS CHECKSUM` for each program and number of threads, with
//! the median time of the passes.

use std::sync::Mutex;
use std::thread;
use std::time::Instant;

const PARTS: usize = 64;

const THREADS: [usize; 4] = [1, 2, 4, 8];

const NUMBERS: usize = 1 << 24;

/// How many rows the grid has, and how many cells a row has.
const ROWS: usize = 1 << 12;
const CELLS: usize = 1 << 11;

/// Numbers that look random and are the same in every run.
struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// From -1 to 1.
    fn float(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

/// Runs an action for each part of the items on some threads, and gives the results in the order of the parts.
fn split<T: Send, R: Send>(items: &mut [T], threads: usize, action: impl Fn(usize, &mut [T]) -> R + Sync) -> Vec<R> {
    let size = items.len() / PARTS;
    let left = Mutex::new(items.chunks_mut(size).enumerate());
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..PARTS).map(|_| None).collect());
    thread::scope(|scope| {
        for _ in 0..threads {
            let (left, results, action) = (&left, &results, &action);
            scope.spawn(move || {
                loop {
                    let next = left.lock().unwrap().next();
                    let Some((part, own)) = next else {
                        return;
                    };
                    let result = action(part * size, own);
                    results.lock().unwrap()[part] = Some(result);
                }
            });
        }
    });
    results.into_inner().unwrap().into_iter().map(|it| it.expect("each part has a result")).collect()
}

fn mix(checksum: u64, bits: u64) -> u64 {
    (checksum ^ bits).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23)
}

/// Updates each number, and adds them up.
fn update_numbers(numbers: &mut [f32], threads: usize) -> u64 {
    let sums = split(numbers, threads, |_, own| {
        let mut sum = 0.0f32;
        for number in own {
            *number = *number * 0.998 + 0.001;
            sum += *number;
        }
        sum
    });
    let mut all = 0.0f32;
    let mut checksum = 0;
    for sum in sums {
        all += sum;
        checksum = mix(checksum, sum.to_bits() as u64);
    }
    mix(checksum, all.to_bits() as u64)
}

/// A grid, whose rows have memory of their own.
type Grid = Vec<Vec<f32>>;

fn make_grid() -> Grid {
    let mut random = Random(2_463_534_242);
    (0..ROWS).map(|_| (0..CELLS).map(|_| random.float() * 100.0).collect()).collect()
}

/// Lets heat spread along each row, whose ends lose some, and adds up what is left.
fn spread_heat(grid: &mut [Vec<f32>], threads: usize) -> u64 {
    let checksums = split(grid, threads, |first, own| {
        let mut checksum = first as u64;
        for row in own {
            let (mut before, mut sum) = (0.0f32, 0.0f32);
            for index in 0..row.len() {
                let here = row[index];
                let after = if index + 1 < row.len() { row[index + 1] } else { 0.0 };
                let next = here * 0.5 + (before + after) * 0.25;
                row[index] = next;
                before = here;
                sum += next;
            }
            checksum = mix(checksum, sum.to_bits() as u64);
        }
        checksum
    });
    checksums.into_iter().fold(0, mix)
}

/// Runs passes over the same start, and prints the median time and the checksum of all.
fn measure<T>(name: &str, passes: usize, make: impl Fn() -> T, update: impl Fn(&mut T, usize) -> u64) {
    for threads in THREADS {
        let mut data = make();
        let mut checksum = 0;
        let mut times = Vec::new();
        for _ in 0..passes {
            let start = Instant::now();
            checksum = mix(checksum, update(&mut data, threads));
            times.push(start.elapsed().as_nanos() as u64);
        }
        times.sort();
        println!("{name} {threads} {} {checksum:016x}", times[times.len() / 2]);
    }
}

fn main() {
    let passes: usize = std::env::args().nth(1).and_then(|word| word.parse().ok()).filter(|&count| count > 0).expect("usage: split PASSES");
    measure(
        "numbers",
        passes,
        || {
            let mut random = Random(1_812_433_253);
            (0..NUMBERS).map(|_| random.float()).collect::<Vec<f32>>()
        },
        |numbers, threads| update_numbers(numbers, threads),
    );
    measure("rows", passes, make_grid, |grid, threads| spread_heat(grid, threads));
}
