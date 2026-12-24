//! Part 1: 12 things that a crate of a large program could have.

use std::collections::{BTreeMap, HashMap};

/// Turns a joint by a matrix of 4 rows.
pub fn turned_1a0(matrix: &[[f32; 4]; 4], point: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for row in 0..4 {
        let mut sum = 0.0f32;
        for column in 0..4 {
            sum += matrix[row][column] * point[column];
        }
        out[row] = sum.max(-8000.0).min(8000.0);
    }
    out
}

pub fn spin_1a0(seed: u64) -> u64 {
    let mut matrix = [[0.0f32; 4]; 4];
    for index in 0..16usize {
        matrix[index / 4][index % 4] = (seed >> index & 15) as f32 * 0.8;
    }
    let mut point = [1.0f32; 4];
    for _ in 0..5 {
        point = turned_1a0(&matrix, point);
    }
    let mut sum = 0.0f64;
    for value in point.iter() {
        sum += f64::from(*value);
    }
    (sum * 16.0) as i64 as u64
}

/// Puts the numbers of each bone in order, and leaves out those that are too small.
fn ordered_1b1(seed: u64) -> Vec<(u32, u32)> {
    let mut items: Vec<(u32, u32)> = Vec::with_capacity(26);
    for index in 0..26u32 {
        let key = (seed >> (index % 32)) as u32 % 2661;
        items.push((key, index));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    items.retain(|item| item.0 >= 174);
    items
}

/// Has them rebuild with a factor that depends on the first one.
pub fn rebuild_all_1b1(seed: u64) -> u64 {
    let items = ordered_1b1(seed);
    let first = match items.first() {
        Some(item) => u64::from(item.0),
        None => return 52,
    };
    let scale = |value: u32| u64::from(value) * 52 + first;
    let sum: u64 = items.iter().map(|item| scale(item.0) ^ u64::from(item.1)).sum();
    let large = items.iter().filter(|item| item.0 % 3 == 0).count();
    let last = items.iter().rev().take(3).fold(0u64, |all, item| all * 31 + u64::from(item.0));
    sum.wrapping_add(last) ^ large as u64
}

/// What a curve holds while the page is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve1a2 {
    pub joint_0: u16,
    pub layer_1: i32,
    pub sprite_2: i32,
    pub curve_3: i32,
    pub joint_4: i32,
    pub weight: f32,
}

impl Curve1a2 {
    /// Makes a curve of a number.
    pub fn new(seed: u64) -> Self {
        Curve1a2 {
            joint_0: (seed >> 2) as u16,
            layer_1: (seed >> 4) as i32,
            sprite_2: (seed >> 7) as i32,
            curve_3: (seed >> 11) as i32,
            joint_4: (seed >> 14) as i32,
            weight: (seed % 769) as f32 * 0.5,
        }
    }

    /// The sum of all that it holds, with a limit for each.
    pub fn total(&self) -> i64 {
        let mut total: i64 = 0;
        let joint_0 = self.joint_0 as i64 % 769;
        total += joint_0 * 69;
        let layer_1 = self.layer_1 as i64 % 770;
        total += layer_1 * 70;
        let sprite_2 = self.sprite_2 as i64 % 771;
        total += sprite_2 * 71;
        let curve_3 = self.curve_3 as i64 % 772;
        total += curve_3 * 72;
        let joint_4 = self.joint_4 as i64 % 773;
        total += joint_4 * 73;
        if total < 0 {
            return -total + 69;
        }
        total
    }

    /// Lets it encode once more, and says whether it had room.
    pub fn encode(&mut self, by: u16) -> bool {
        self.weight = self.weight * 0.75 + by as f32;
        match self.joint_0.checked_add(by) {
            Some(next) => {
                self.joint_0 = next;
                true
            }
            None => {
                self.joint_0 = 0;
                false
            }
        }
    }
}

/// Makes some of these and adds them up.
pub fn encode_1a2(seed: u64) -> u64 {
    let mut sum: u64 = 0;
    for index in 0..10u64 {
        let mut own = Curve1a2::new(seed.wrapping_mul(index + 69));
        if own.encode(3) {
            sum = sum.wrapping_add(own.total() as u64);
        } else {
            sum ^= index << 7;
        }
    }
    sum
}

/// Turns a curve by a matrix of 3 rows.
pub fn turned_1b3(matrix: &[[f32; 3]; 3], point: [f32; 3]) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    for row in 0..3 {
        let mut sum = 0.0f32;
        for column in 0..3 {
            sum += matrix[row][column] * point[column];
        }
        out[row] = sum.max(-6000.0).min(6000.0);
    }
    out
}

pub fn spin_1b3(seed: u64) -> u64 {
    let mut matrix = [[0.0f32; 3]; 3];
    for index in 0..9usize {
        matrix[index / 3][index % 3] = (seed >> index & 15) as f32 * 0.6;
    }
    let mut point = [1.0f32; 3];
    for _ in 0..5 {
        point = turned_1b3(&matrix, point);
    }
    let mut sum = 0.0f64;
    for value in point.iter() {
        sum += f64::from(*value);
    }
    (sum * 16.0) as i64 as u64
}

/// Holds the last 5 values that were given to it.
pub struct SoundPool1a4<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> SoundPool1a4<T> {
    pub fn new() -> Self {
        SoundPool1a4 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 5 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 5;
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

fn fill_1a4<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: SoundPool1a4<T> = SoundPool1a4::new();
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

pub fn pools_1a4(seed: u64) -> u64 {
    let first: Vec<u8> = (0..8u32).map(|index| (seed >> index) as u8).collect();
    let second: Vec<u64> = (0..10u32).map(|index| (seed >> (index * 2)) as u64).collect();
    fill_1a4(&first) ^ fill_1a4(&second)
}

/// Counts how often each sprite comes, and looks some of them up.
pub fn count_1b5(seed: u64) -> u64 {
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    let mut state = seed | 1;
    for index in 0..48u32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let key = (state >> 57) as u32 % 22 + index % 3;
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut total = 0u64;
    for key in 0..11u32 {
        if let Some(count) = counts.get(&key) {
            total += u64::from(key) * u64::from(*count);
        } else {
            total += 5;
        }
    }
    if counts.remove(&3).is_some() {
        total += counts.len() as u64;
    }
    total
}

/// Writes the frame as it is in a file.
fn written_1a6(seed: u64) -> String {
    let mut text = String::from("tile");
    for index in 0..7u64 {
        text.push(';');
        text.push_str(&(seed >> (index * 6) & 2182).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_1a6(text: &str) -> Result<Vec<u32>, usize> {
    let mut numbers = Vec::new();
    for (index, word) in text.split(';').enumerate() {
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

fn checked_1a6(text: &str) -> Result<u64, usize> {
    let numbers = read_1a6(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_1a6(seed: u64) -> u64 {
    match checked_1a6(&written_1a6(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// Writes the sound as it is in a file.
fn written_1b7(seed: u64) -> String {
    let mut text = String::from("event");
    for index in 0..6u64 {
        text.push('/');
        text.push_str(&(seed >> (index * 7) & 1926).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_1b7(text: &str) -> Result<Vec<u32>, usize> {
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

fn checked_1b7(text: &str) -> Result<u64, usize> {
    let numbers = read_1b7(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_1b7(seed: u64) -> u64 {
    match checked_1b7(&written_1b7(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// What a layer holds while the sprite is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer1a8 {
    pub bone_0: i32,
    pub track_1: u16,
    pub panel_2: i16,
    pub joint_3: i64,
    pub shape_4: i16,
    pub weight: f32,
}

impl Layer1a8 {
    /// Makes a layer of a number.
    pub fn new(seed: u64) -> Self {
        Layer1a8 {
            bone_0: (seed >> 0) as i32,
            track_1: (seed >> 3) as u16,
            panel_2: (seed >> 7) as i16,
            joint_3: (seed >> 9) as i64,
            shape_4: (seed >> 13) as i16,
            weight: (seed % 137) as f32 * 0.5,
        }
    }

    /// The sum of all that it holds, with a limit for each.
    pub fn total(&self) -> i64 {
        let mut total: i64 = 0;
        let bone_0 = self.bone_0 as i64 % 137;
        total += bone_0 * 16;
        let track_1 = self.track_1 as i64 % 138;
        total += track_1 * 17;
        let panel_2 = self.panel_2 as i64 % 139;
        total += panel_2 * 18;
        let joint_3 = self.joint_3 as i64 % 140;
        total += joint_3 * 19;
        let shape_4 = self.shape_4 as i64 % 141;
        total += shape_4 * 20;
        if total < 0 {
            return -total + 16;
        }
        total
    }

    /// Lets it sample once more, and says whether it had room.
    pub fn sample(&mut self, by: i32) -> bool {
        self.weight = self.weight * 0.75 + by as f32;
        match self.bone_0.checked_add(by) {
            Some(next) => {
                self.bone_0 = next;
                true
            }
            None => {
                self.bone_0 = 0;
                false
            }
        }
    }
}

/// Makes some of these and adds them up.
pub fn sample_1a8(seed: u64) -> u64 {
    let mut sum: u64 = 0;
    for index in 0..5u64 {
        let mut own = Layer1a8::new(seed.wrapping_mul(index + 16));
        if own.sample(5) {
            sum = sum.wrapping_add(own.total() as u64);
        } else {
            sum ^= index << 7;
        }
    }
    sum
}

/// The ways in which a event can end.
#[derive(Clone, Debug, PartialEq)]
pub enum BrushKind1b9 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_1b9(seed: u64) -> BrushKind1b9 {
    match seed % 5 {
        0 => BrushKind1b9::Empty,
        1 | 2 => BrushKind1b9::Point { x: (seed % 248) as i32, y: 24 - (seed % 7) as i32 },
        3 => BrushKind1b9::Span((seed % 248) as u32, 8),
        _ => BrushKind1b9::Named(format!("shape {}", seed % 248)),
    }
}

/// How much room it takes.
pub fn room_1b9(kind: &BrushKind1b9) -> u64 {
    match kind {
        BrushKind1b9::Empty => 8,
        BrushKind1b9::Point { x, y } if x > y => (x - y) as u64,
        BrushKind1b9::Point { x, y } => (y - x) as u64 + 24,
        BrushKind1b9::Span(from, count) => u64::from(*from) * u64::from(*count),
        BrushKind1b9::Named(name) => name.len() as u64 * 24,
    }
}

pub fn visit_1b9(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..8 {
        let kind = choose_1b9(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_1b9(&kind);
    }
    sum
}

/// Holds the last 12 values that were given to it.
pub struct LayerPool1a10<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> LayerPool1a10<T> {
    pub fn new() -> Self {
        LayerPool1a10 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 12 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 12;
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

fn fill_1a10<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: LayerPool1a10<T> = LayerPool1a10::new();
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

pub fn pools_1a10(seed: u64) -> u64 {
    let first: Vec<u8> = (0..15u32).map(|index| (seed >> index) as u8).collect();
    let second: Vec<u64> = (0..17u32).map(|index| (seed >> (index * 2)) as u64).collect();
    fill_1a10(&first) ^ fill_1a10(&second)
}

/// Puts the numbers of each page in order, and leaves out those that are too small.
fn ordered_1b11(seed: u64) -> Vec<(u32, u32)> {
    let mut items: Vec<(u32, u32)> = Vec::with_capacity(15);
    for index in 0..15u32 {
        let key = (seed >> (index % 32)) as u32 % 2999;
        items.push((key, index));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    items.retain(|item| item.0 >= 207);
    items
}

/// Has them combine with a factor that depends on the first one.
pub fn combine_all_1b11(seed: u64) -> u64 {
    let items = ordered_1b11(seed);
    let first = match items.first() {
        Some(item) => u64::from(item.0),
        None => return 91,
    };
    let scale = |value: u32| u64::from(value) * 91 + first;
    let sum: u64 = items.iter().map(|item| scale(item.0) ^ u64::from(item.1)).sum();
    let large = items.iter().filter(|item| item.0 % 6 == 0).count();
    let last = items.iter().rev().take(3).fold(0u64, |all, item| all * 31 + u64::from(item.0));
    sum.wrapping_add(last) ^ large as u64
}

/// Uses all of them.
pub fn run(seed: u64) -> u64 {
    let mut sum = seed;
    sum = sum.rotate_left(1) ^ spin_1a0(seed);
    sum = sum.rotate_left(1) ^ rebuild_all_1b1(seed);
    sum = sum.rotate_left(1) ^ encode_1a2(seed);
    sum = sum.rotate_left(1) ^ spin_1b3(seed);
    sum = sum.rotate_left(1) ^ pools_1a4(seed);
    sum = sum.rotate_left(1) ^ count_1b5(seed);
    sum = sum.rotate_left(1) ^ round_trip_1a6(seed);
    sum = sum.rotate_left(1) ^ round_trip_1b7(seed);
    sum = sum.rotate_left(1) ^ sample_1a8(seed);
    sum = sum.rotate_left(1) ^ visit_1b9(seed);
    sum = sum.rotate_left(1) ^ pools_1a10(seed);
    sum = sum.rotate_left(1) ^ combine_all_1b11(seed);
    sum
}
