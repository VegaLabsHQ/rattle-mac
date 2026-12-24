//! Part 0: 11 things that a crate of a large program could have.

use std::collections::{BTreeMap, HashMap};

/// Counts how often each bone comes, and looks some of them up.
pub fn count_0a0(seed: u64) -> u64 {
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    let mut state = seed | 1;
    for index in 0..16u32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let key = (state >> 57) as u32 % 7 + index % 3;
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut total = 0u64;
    for key in 0..12u32 {
        if let Some(count) = counts.get(&key) {
            total += u64::from(key) * u64::from(*count);
        } else {
            total += 3;
        }
    }
    if counts.remove(&3).is_some() {
        total += counts.len() as u64;
    }
    total
}

/// Writes the layer as it is in a file.
fn written_0b1(seed: u64) -> String {
    let mut text = String::from("layer");
    for index in 0..3u64 {
        text.push(',');
        text.push_str(&(seed >> (index * 6) & 1016).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_0b1(text: &str) -> Result<Vec<u32>, usize> {
    let mut numbers = Vec::new();
    for (index, word) in text.split(',').enumerate() {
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

fn checked_0b1(text: &str) -> Result<u64, usize> {
    let numbers = read_0b1(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_0b1(seed: u64) -> u64 {
    match checked_0b1(&written_0b1(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// The ways in which a brush can end.
#[derive(Clone, Debug, PartialEq)]
pub enum SpriteKind0a2 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_0a2(seed: u64) -> SpriteKind0a2 {
    match seed % 5 {
        0 => SpriteKind0a2::Empty,
        1 | 2 => SpriteKind0a2::Point { x: (seed % 226) as i32, y: 27 - (seed % 7) as i32 },
        3 => SpriteKind0a2::Span((seed % 226) as u32, 7),
        _ => SpriteKind0a2::Named(format!("brush {}", seed % 226)),
    }
}

/// How much room it takes.
pub fn room_0a2(kind: &SpriteKind0a2) -> u64 {
    match kind {
        SpriteKind0a2::Empty => 7,
        SpriteKind0a2::Point { x, y } if x > y => (x - y) as u64,
        SpriteKind0a2::Point { x, y } => (y - x) as u64 + 27,
        SpriteKind0a2::Span(from, count) => u64::from(*from) * u64::from(*count),
        SpriteKind0a2::Named(name) => name.len() as u64 * 27,
    }
}

pub fn visit_0a2(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..10 {
        let kind = choose_0a2(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_0a2(&kind);
    }
    sum
}

/// The ways in which a joint can end.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundKind0b3 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_0b3(seed: u64) -> SoundKind0b3 {
    match seed % 5 {
        0 => SoundKind0b3::Empty,
        1 | 2 => SoundKind0b3::Point { x: (seed % 282) as i32, y: 19 - (seed % 7) as i32 },
        3 => SoundKind0b3::Span((seed % 282) as u32, 7),
        _ => SoundKind0b3::Named(format!("shape {}", seed % 282)),
    }
}

/// How much room it takes.
pub fn room_0b3(kind: &SoundKind0b3) -> u64 {
    match kind {
        SoundKind0b3::Empty => 7,
        SoundKind0b3::Point { x, y } if x > y => (x - y) as u64,
        SoundKind0b3::Point { x, y } => (y - x) as u64 + 19,
        SoundKind0b3::Span(from, count) => u64::from(*from) * u64::from(*count),
        SoundKind0b3::Named(name) => name.len() as u64 * 19,
    }
}

pub fn visit_0b3(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..7 {
        let kind = choose_0b3(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_0b3(&kind);
    }
    sum
}

/// What a page holds while the sprite is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page0a4 {
    pub sprite_0: i64,
    pub sound_1: i32,
    pub curve_2: u8,
    pub layer_3: u8,
    pub light_4: i16,
    pub weight: f32,
}

impl Page0a4 {
    /// Makes a page of a number.
    pub fn new(seed: u64) -> Self {
        Page0a4 {
            sprite_0: (seed >> 2) as i64,
            sound_1: (seed >> 3) as i32,
            curve_2: (seed >> 7) as u8,
            layer_3: (seed >> 10) as u8,
            light_4: (seed >> 13) as i16,
            weight: (seed % 176) as f32 * 0.5,
        }
    }

    /// The sum of all that it holds, with a limit for each.
    pub fn total(&self) -> i64 {
        let mut total: i64 = 0;
        let sprite_0 = self.sprite_0 as i64 % 176;
        total += sprite_0 * 56;
        let sound_1 = self.sound_1 as i64 % 177;
        total += sound_1 * 57;
        let curve_2 = self.curve_2 as i64 % 178;
        total += curve_2 * 58;
        let layer_3 = self.layer_3 as i64 % 179;
        total += layer_3 * 59;
        let light_4 = self.light_4 as i64 % 180;
        total += light_4 * 60;
        if total < 0 {
            return -total + 56;
        }
        total
    }

    /// Lets it encode once more, and says whether it had room.
    pub fn encode(&mut self, by: i64) -> bool {
        self.weight = self.weight * 0.75 + by as f32;
        match self.sprite_0.checked_add(by) {
            Some(next) => {
                self.sprite_0 = next;
                true
            }
            None => {
                self.sprite_0 = 0;
                false
            }
        }
    }
}

/// Makes some of these and adds them up.
pub fn encode_0a4(seed: u64) -> u64 {
    let mut sum: u64 = 0;
    for index in 0..10u64 {
        let mut own = Page0a4::new(seed.wrapping_mul(index + 56));
        if own.encode(4) {
            sum = sum.wrapping_add(own.total() as u64);
        } else {
            sum ^= index << 7;
        }
    }
    sum
}

/// Holds the last 11 values that were given to it.
pub struct PanelPool0b5<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> PanelPool0b5<T> {
    pub fn new() -> Self {
        PanelPool0b5 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 11 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 11;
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

fn fill_0b5<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: PanelPool0b5<T> = PanelPool0b5::new();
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

pub fn pools_0b5(seed: u64) -> u64 {
    let first: Vec<u32> = (0..14u32).map(|index| (seed >> index) as u32).collect();
    let second: Vec<u8> = (0..16u32).map(|index| (seed >> (index * 2)) as u8).collect();
    fill_0b5(&first) ^ fill_0b5(&second)
}

/// Holds the last 4 values that were given to it.
pub struct BrushPool0a6<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> BrushPool0a6<T> {
    pub fn new() -> Self {
        BrushPool0a6 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 4 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 4;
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

fn fill_0a6<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: BrushPool0a6<T> = BrushPool0a6::new();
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

pub fn pools_0a6(seed: u64) -> u64 {
    let first: Vec<u32> = (0..7u32).map(|index| (seed >> index) as u32).collect();
    let second: Vec<u8> = (0..9u32).map(|index| (seed >> (index * 2)) as u8).collect();
    fill_0a6(&first) ^ fill_0a6(&second)
}

/// Counts how often each bone comes, and looks some of them up.
pub fn count_0b7(seed: u64) -> u64 {
    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut state = seed | 1;
    for index in 0..50u32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let key = (state >> 53) as u32 % 9 + index % 3;
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut total = 0u64;
    for key in 0..20u32 {
        if let Some(count) = counts.get(&key) {
            total += u64::from(key) * u64::from(*count);
        } else {
            total += 2;
        }
    }
    if counts.remove(&3).is_some() {
        total += counts.len() as u64;
    }
    total
}

/// Holds the last 12 values that were given to it.
pub struct LayerPool0a8<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> LayerPool0a8<T> {
    pub fn new() -> Self {
        LayerPool0a8 { items: Vec::new(), next: 0 }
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

fn fill_0a8<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: LayerPool0a8<T> = LayerPool0a8::new();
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

pub fn pools_0a8(seed: u64) -> u64 {
    let first: Vec<u32> = (0..15u32).map(|index| (seed >> index) as u32).collect();
    let second: Vec<u8> = (0..17u32).map(|index| (seed >> (index * 2)) as u8).collect();
    fill_0a8(&first) ^ fill_0a8(&second)
}

/// Holds the last 15 values that were given to it.
pub struct BrushPool0b9<T> {
    items: Vec<T>,
    next: usize,
}

impl<T: Copy + PartialOrd> BrushPool0b9<T> {
    pub fn new() -> Self {
        BrushPool0b9 { items: Vec::new(), next: 0 }
    }

    /// Adds a value, and gives the one whose place it takes.
    pub fn put(&mut self, item: T) -> Option<T> {
        if self.items.len() < 15 {
            self.items.push(item);
            return None;
        }
        let old = self.items[self.next];
        self.items[self.next] = item;
        self.next = (self.next + 1) % 15;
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

fn fill_0b9<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {
    let mut pool: BrushPool0b9<T> = BrushPool0b9::new();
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

pub fn pools_0b9(seed: u64) -> u64 {
    let first: Vec<u16> = (0..18u32).map(|index| (seed >> index) as u16).collect();
    let second: Vec<u64> = (0..20u32).map(|index| (seed >> (index * 2)) as u64).collect();
    fill_0b9(&first) ^ fill_0b9(&second)
}

/// Writes the sound as it is in a file.
fn written_0a10(seed: u64) -> String {
    let mut text = String::from("frame");
    for index in 0..6u64 {
        text.push(';');
        text.push_str(&(seed >> (index * 6) & 2203).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_0a10(text: &str) -> Result<Vec<u32>, usize> {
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

fn checked_0a10(text: &str) -> Result<u64, usize> {
    let numbers = read_0a10(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_0a10(seed: u64) -> u64 {
    match checked_0a10(&written_0a10(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// Uses all of them.
pub fn run(seed: u64) -> u64 {
    let mut sum = seed;
    sum = sum.rotate_left(1) ^ count_0a0(seed);
    sum = sum.rotate_left(1) ^ round_trip_0b1(seed);
    sum = sum.rotate_left(1) ^ visit_0a2(seed);
    sum = sum.rotate_left(1) ^ visit_0b3(seed);
    sum = sum.rotate_left(1) ^ encode_0a4(seed);
    sum = sum.rotate_left(1) ^ pools_0b5(seed);
    sum = sum.rotate_left(1) ^ pools_0a6(seed);
    sum = sum.rotate_left(1) ^ count_0b7(seed);
    sum = sum.rotate_left(1) ^ pools_0a8(seed);
    sum = sum.rotate_left(1) ^ pools_0b9(seed);
    sum = sum.rotate_left(1) ^ round_trip_0a10(seed);
    sum
}
