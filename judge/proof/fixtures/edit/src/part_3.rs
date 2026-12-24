//! Part 3: 11 things that a crate of a large program could have.

use std::collections::{BTreeMap, HashMap};

/// The ways in which a sprite can end.
#[derive(Clone, Debug, PartialEq)]
pub enum TileKind3a0 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_3a0(seed: u64) -> TileKind3a0 {
    match seed % 5 {
        0 => TileKind3a0::Empty,
        1 | 2 => TileKind3a0::Point { x: (seed % 209) as i32, y: 30 - (seed % 7) as i32 },
        3 => TileKind3a0::Span((seed % 209) as u32, 11),
        _ => TileKind3a0::Named(format!("asset {}", seed % 209)),
    }
}

/// How much room it takes.
pub fn room_3a0(kind: &TileKind3a0) -> u64 {
    match kind {
        TileKind3a0::Empty => 11,
        TileKind3a0::Point { x, y } if x > y => (x - y) as u64,
        TileKind3a0::Point { x, y } => (y - x) as u64 + 30,
        TileKind3a0::Span(from, count) => u64::from(*from) * u64::from(*count),
        TileKind3a0::Named(name) => name.len() as u64 * 30,
    }
}

pub fn visit_3a0(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..5 {
        let kind = choose_3a0(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_3a0(&kind);
    }
    sum
}

/// A step that keeps something between two calls.
pub trait Rebuild3b1 {
    fn step(&mut self, input: u64) -> u64;

    fn name(&self) -> &str {
        "tile"
    }
}

pub struct LightPart3b1A {
    kept: u64,
}

impl Rebuild3b1 for LightPart3b1A {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(24) ^ input.wrapping_add(120);
        self.kept
    }

    fn name(&self) -> &str {
        "advance"
    }
}

pub struct BonePart3b1B {
    kept: u64,
    history: Vec<u32>,
}

impl Rebuild3b1 for BonePart3b1B {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(3) ^ input.wrapping_add(447);
        self.history.push((self.kept >> 40) as u32);
        self.kept + self.history.len() as u64
    }
}

pub struct SpritePart3b1C {
    kept: u64,
}

impl Rebuild3b1 for SpritePart3b1C {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(10) ^ input.wrapping_add(202);
        self.kept
    }
}

pub struct EventPart3b1D {
    kept: u64,
    history: Vec<u32>,
}

impl Rebuild3b1 for EventPart3b1D {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(21) ^ input.wrapping_add(319);
        self.history.push((self.kept >> 40) as u32);
        self.kept + self.history.len() as u64
    }
}

/// Has all of them take a step, some times.
pub fn drive_3b1(seed: u64) -> u64 {
    let mut steps: Vec<Box<dyn Rebuild3b1>> = Vec::new();
    steps.push(Box::new(LightPart3b1A { kept: seed ^ 0 }));
    steps.push(Box::new(BonePart3b1B { kept: seed ^ 1, history: Vec::new() }));
    steps.push(Box::new(SpritePart3b1C { kept: seed ^ 2 }));
    steps.push(Box::new(EventPart3b1D { kept: seed ^ 3, history: Vec::new() }));
    let mut sum = 0u64;
    for round in 0..5u64 {
        for step in steps.iter_mut() {
            sum = sum.wrapping_add(step.step(round + seed)) ^ step.name().len() as u64;
        }
    }
    sum
}

/// Counts how often each page comes, and looks some of them up.
pub fn count_3a2(seed: u64) -> u64 {
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    let mut state = seed | 1;
    for index in 0..35u32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let key = (state >> 54) as u32 % 5 + index % 3;
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut total = 0u64;
    for key in 0..22u32 {
        if let Some(count) = counts.get(&key) {
            total += u64::from(key) * u64::from(*count);
        } else {
            total += 1;
        }
    }
    if counts.remove(&3).is_some() {
        total += counts.len() as u64;
    }
    total
}

/// Holds the last 7 values that were given to it.
pub struct BrushPool3b3<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> BrushPool3b3<T> {
    pub fn new() -> Self {
        BrushPool3b3 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 7 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 7;
        Some(old)
    }

    /// The largest value.
    pub fn largest(&self) -> Option<T> {
        let mut best = *self.items.first()?;
        for item in self.items.iter() {
            if *item > best {
                best = *item;
            }
        }
        Some(best)
    }
}

fn fill_3b3<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: BrushPool3b3<T> = BrushPool3b3::new();
    let mut sum = 0u64;
    for value in values.iter() {
        if let Some(old) = pool.put(*value) {
            sum = sum.wrapping_mul(3).wrapping_add(old.into());
        }
    }
    match pool.largest() {
        Some(best) => sum ^ best.into(),
        None => sum,
    }
}

pub fn pools_3b3(seed: u64) -> u64 {
    let first: Vec<u16> = (0..10u32).map(|index| (seed >> index) as u16).collect();
    let second: Vec<u64> = (0..12u32).map(|index| (seed >> (index * 2)) as u64).collect();
    fill_3b3(&first) ^ fill_3b3(&second)
}

/// Holds the last 7 values that were given to it.
pub struct TrackPool3a4<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> TrackPool3a4<T> {
    pub fn new() -> Self {
        TrackPool3a4 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 7 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 7;
        Some(old)
    }

    /// The largest value.
    pub fn largest(&self) -> Option<T> {
        let mut best = *self.items.first()?;
        for item in self.items.iter() {
            if *item > best {
                best = *item;
            }
        }
        Some(best)
    }
}

fn fill_3a4<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: TrackPool3a4<T> = TrackPool3a4::new();
    let mut sum = 0u64;
    for value in values.iter() {
        if let Some(old) = pool.put(*value) {
            sum = sum.wrapping_mul(3).wrapping_add(old.into());
        }
    }
    match pool.largest() {
        Some(best) => sum ^ best.into(),
        None => sum,
    }
}

pub fn pools_3a4(seed: u64) -> u64 {
    let first: Vec<u16> = (0..10u32).map(|index| (seed >> index) as u16).collect();
    let second: Vec<u64> = (0..12u32).map(|index| (seed >> (index * 2)) as u64).collect();
    fill_3a4(&first) ^ fill_3a4(&second)
}

/// Puts the numbers of each asset in order, and leaves out those that are too small.
fn ordered_3b5(seed: u64) -> Vec<(u32, u32)> {
    let mut items: Vec<(u32, u32)> = Vec::with_capacity(15);
    for index in 0..15u32 {
        let key = (seed >> (index % 32)) as u32 % 7131;
        items.push((key, index));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    items.retain(|item| item.0 >= 203);
    items
}

/// Has them resolve with a factor that depends on the first one.
pub fn resolve_all_3b5(seed: u64) -> u64 {
    let items = ordered_3b5(seed);
    let first = match items.first() {
        Some(item) => u64::from(item.0),
        None => return 24,
    };
    let scale = |value: u32| u64::from(value) * 24 + first;
    let sum: u64 = items.iter().map(|item| scale(item.0) ^ u64::from(item.1)).sum();
    let large = items.iter().filter(|item| item.0 % 4 == 0).count();
    let last = items.iter().rev().take(3).fold(0u64, |all, item| all * 31 + u64::from(item.0));
    sum.wrapping_add(last) ^ large as u64
}

/// Turns a shape by a matrix of 4 rows.
pub fn turned_3a6(matrix: &[[f32; 4]; 4], point: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for row in 0..4 {
        let mut sum = 0.0f32;
        for column in 0..4 {
            sum += matrix[row][column] * point[column];
        }
        out[row] = sum.max(-3000.0).min(3000.0);
    }
    out
}

pub fn spin_3a6(seed: u64) -> u64 {
    let mut matrix = [[0.0f32; 4]; 4];
    for index in 0..16usize {
        matrix[index / 4][index % 4] = (seed >> index & 15) as f32 * 0.3;
    }
    let mut point = [1.0f32; 4];
    for _ in 0..3 {
        point = turned_3a6(&matrix, point);
    }
    let mut sum = 0.0f64;
    for value in point.iter() {
        sum += f64::from(*value);
    }
    (sum * 16.0) as i64 as u64
}

/// The ways in which a bone can end.
#[derive(Clone, Debug, PartialEq)]
pub enum CurveKind3b7 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_3b7(seed: u64) -> CurveKind3b7 {
    match seed % 5 {
        0 => CurveKind3b7::Empty,
        1 | 2 => CurveKind3b7::Point { x: (seed % 63) as i32, y: 9 - (seed % 7) as i32 },
        3 => CurveKind3b7::Span((seed % 63) as u32, 1),
        _ => CurveKind3b7::Named(format!("bone {}", seed % 63)),
    }
}

/// How much room it takes.
pub fn room_3b7(kind: &CurveKind3b7) -> u64 {
    match kind {
        CurveKind3b7::Empty => 1,
        CurveKind3b7::Point { x, y } if x > y => (x - y) as u64,
        CurveKind3b7::Point { x, y } => (y - x) as u64 + 9,
        CurveKind3b7::Span(from, count) => u64::from(*from) * u64::from(*count),
        CurveKind3b7::Named(name) => name.len() as u64 * 9,
    }
}

pub fn visit_3b7(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..9 {
        let kind = choose_3b7(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_3b7(&kind);
    }
    sum
}

/// Holds the last 10 values that were given to it.
pub struct TilePool3a8<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> TilePool3a8<T> {
    pub fn new() -> Self {
        TilePool3a8 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 10 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 10;
        Some(old)
    }

    /// The largest value.
    pub fn largest(&self) -> Option<T> {
        let mut best = *self.items.first()?;
        for item in self.items.iter() {
            if *item > best {
                best = *item;
            }
        }
        Some(best)
    }
}

fn fill_3a8<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: TilePool3a8<T> = TilePool3a8::new();
    let mut sum = 0u64;
    for value in values.iter() {
        if let Some(old) = pool.put(*value) {
            sum = sum.wrapping_mul(3).wrapping_add(old.into());
        }
    }
    match pool.largest() {
        Some(best) => sum ^ best.into(),
        None => sum,
    }
}

pub fn pools_3a8(seed: u64) -> u64 {
    let first: Vec<u8> = (0..13u32).map(|index| (seed >> index) as u8).collect();
    let second: Vec<u64> = (0..15u32).map(|index| (seed >> (index * 2)) as u64).collect();
    fill_3a8(&first) ^ fill_3a8(&second)
}

/// What a joint holds while the panel is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint3b9 {
    pub tile_0: u16,
    pub sound_1: u8,
    pub shape_2: u8,
    pub light_3: i16,
    pub sound_4: u16,
    pub track_5: u16,
    pub weight: f32,
}

impl Joint3b9 {
    /// Makes a joint of a number.
    pub fn new(seed: u64) -> Self {
        Joint3b9 {
            tile_0: (seed >> 2) as u16,
            sound_1: (seed >> 3) as u8,
            shape_2: (seed >> 7) as u8,
            light_3: (seed >> 11) as i16,
            sound_4: (seed >> 13) as u16,
            track_5: (seed >> 15) as u16,
            weight: (seed % 467) as f32 * 0.5,
        }
    }

    /// The sum of all that it holds, with a limit for each.
    pub fn total(&self) -> i64 {
        let mut total: i64 = 0;
        let tile_0 = self.tile_0 as i64 % 467;
        total += tile_0 * 13;
        let sound_1 = self.sound_1 as i64 % 468;
        total += sound_1 * 14;
        let shape_2 = self.shape_2 as i64 % 469;
        total += shape_2 * 15;
        let light_3 = self.light_3 as i64 % 470;
        total += light_3 * 16;
        let sound_4 = self.sound_4 as i64 % 471;
        total += sound_4 * 17;
        let track_5 = self.track_5 as i64 % 472;
        total += track_5 * 18;
        if total < 0 {
            return -total + 13;
        }
        total
    }

    /// Lets it resolve once more, and says whether it had room.
    pub fn resolve(&mut self, by: u16) -> bool {
        self.weight = self.weight * 0.75 + by as f32;
        match self.tile_0.checked_add(by) {
            Some(next) => {
                self.tile_0 = next;
                true
            }
            None => {
                self.tile_0 = 0;
                false
            }
        }
    }
}

/// Makes some of these and adds them up.
pub fn resolve_3b9(seed: u64) -> u64 {
    let mut sum: u64 = 0;
    for index in 0..7u64 {
        let mut own = Joint3b9::new(seed.wrapping_mul(index + 13));
        if own.resolve(6) {
            sum = sum.wrapping_add(own.total() as u64);
        } else {
            sum ^= index << 7;
        }
    }
    sum
}

/// Writes the brush as it is in a file.
fn written_3a10(seed: u64) -> String {
    let mut text = String::from("bone");
    for index in 0..4u64 {
        text.push('/');
        text.push_str(&(seed >> (index * 7) & 1936).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_3a10(text: &str) -> Result<Vec<u32>, usize> {
    let mut numbers = Vec::new();
    for (index, word) in text.split('/').enumerate() {
        if index == 0 {
            continue;
        }
        match word.parse::<u32>() {
            Ok(number) => numbers.push(number),
            Err(_) => return Err(index),
        }
    }
    Ok(numbers)
}

fn checked_3a10(text: &str) -> Result<u64, usize> {
    let numbers = read_3a10(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_3a10(seed: u64) -> u64 {
    match checked_3a10(&written_3a10(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// Uses all of them.
pub fn run(seed: u64) -> u64 {
    let mut sum = seed;
    sum = sum.rotate_left(1) ^ visit_3a0(seed);
    sum = sum.rotate_left(1) ^ drive_3b1(seed);
    sum = sum.rotate_left(1) ^ count_3a2(seed);
    sum = sum.rotate_left(1) ^ pools_3b3(seed);
    sum = sum.rotate_left(1) ^ pools_3a4(seed);
    sum = sum.rotate_left(1) ^ resolve_all_3b5(seed);
    sum = sum.rotate_left(1) ^ spin_3a6(seed);
    sum = sum.rotate_left(1) ^ visit_3b7(seed);
    sum = sum.rotate_left(1) ^ pools_3a8(seed);
    sum = sum.rotate_left(1) ^ resolve_3b9(seed);
    sum = sum.rotate_left(1) ^ round_trip_3a10(seed);
    sum
}
