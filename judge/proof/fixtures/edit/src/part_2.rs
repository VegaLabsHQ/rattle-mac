//! Part 2: 12 things that a crate of a large program could have.

use std::collections::{BTreeMap, HashMap};

/// The ways in which a layer can end.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerKind2a0 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_2a0(seed: u64) -> LayerKind2a0 {
    match seed % 5 {
        0 => LayerKind2a0::Empty,
        1 | 2 => LayerKind2a0::Point { x: (seed % 8) as i32, y: 24 - (seed % 7) as i32 },
        3 => LayerKind2a0::Span((seed % 8) as u32, 8),
        _ => LayerKind2a0::Named(format!("tile {}", seed % 8)),
    }
}

/// How much room it takes.
pub fn room_2a0(kind: &LayerKind2a0) -> u64 {
    match kind {
        LayerKind2a0::Empty => 8,
        LayerKind2a0::Point { x, y } if x > y => (x - y) as u64,
        LayerKind2a0::Point { x, y } => (y - x) as u64 + 24,
        LayerKind2a0::Span(from, count) => u64::from(*from) * u64::from(*count),
        LayerKind2a0::Named(name) => name.len() as u64 * 24,
    }
}

pub fn visit_2a0(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..5 {
        let kind = choose_2a0(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_2a0(&kind);
    }
    sum
}

/// The ways in which a tile can end.
#[derive(Clone, Debug, PartialEq)]
pub enum AssetKind2b1 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_2b1(seed: u64) -> AssetKind2b1 {
    match seed % 5 {
        0 => AssetKind2b1::Empty,
        1 | 2 => AssetKind2b1::Point { x: (seed % 169) as i32, y: 10 - (seed % 7) as i32 },
        3 => AssetKind2b1::Span((seed % 169) as u32, 2),
        _ => AssetKind2b1::Named(format!("event {}", seed % 169)),
    }
}

/// How much room it takes.
pub fn room_2b1(kind: &AssetKind2b1) -> u64 {
    match kind {
        AssetKind2b1::Empty => 2,
        AssetKind2b1::Point { x, y } if x > y => (x - y) as u64,
        AssetKind2b1::Point { x, y } => (y - x) as u64 + 10,
        AssetKind2b1::Span(from, count) => u64::from(*from) * u64::from(*count),
        AssetKind2b1::Named(name) => name.len() as u64 * 10,
    }
}

pub fn visit_2b1(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..8 {
        let kind = choose_2b1(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_2b1(&kind);
    }
    sum
}

/// Counts how often each shape comes, and looks some of them up.
pub fn count_2a2(seed: u64) -> u64 {
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    let mut state = seed | 1;
    for index in 0..24u32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let key = (state >> 59) as u32 % 13 + index % 3;
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut total = 0u64;
    for key in 0..10u32 {
        if let Some(count) = counts.get(&key) {
            total += u64::from(key) * u64::from(*count);
        } else {
            total += 4;
        }
    }
    if counts.remove(&3).is_some() {
        total += counts.len() as u64;
    }
    total
}

/// Writes the track as it is in a file.
fn written_2b3(seed: u64) -> String {
    let mut text = String::from("frame");
    for index in 0..6u64 {
        text.push('|');
        text.push_str(&(seed >> (index * 8) & 985).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_2b3(text: &str) -> Result<Vec<u32>, usize> {
    let mut numbers = Vec::new();
    for (index, word) in text.split('|').enumerate() {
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

fn checked_2b3(text: &str) -> Result<u64, usize> {
    let numbers = read_2b3(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_2b3(seed: u64) -> u64 {
    match checked_2b3(&written_2b3(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// Writes the tile as it is in a file.
fn written_2a4(seed: u64) -> String {
    let mut text = String::from("joint");
    for index in 0..3u64 {
        text.push('|');
        text.push_str(&(seed >> (index * 8) & 412).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_2a4(text: &str) -> Result<Vec<u32>, usize> {
    let mut numbers = Vec::new();
    for (index, word) in text.split('|').enumerate() {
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

fn checked_2a4(text: &str) -> Result<u64, usize> {
    let numbers = read_2a4(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_2a4(seed: u64) -> u64 {
    match checked_2a4(&written_2a4(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// What a track holds while the brush is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track2b5 {
    pub sprite_0: u16,
    pub panel_1: i32,
    pub joint_2: i16,
    pub tile_3: i32,
    pub weight: f32,
}

impl Track2b5 {
    /// Makes a track of a number.
    pub fn new(seed: u64) -> Self {
        Track2b5 {
            sprite_0: (seed >> 0) as u16,
            panel_1: (seed >> 3) as i32,
            joint_2: (seed >> 8) as i16,
            tile_3: (seed >> 11) as i32,
            weight: (seed % 302) as f32 * 0.5,
        }
    }

    /// The sum of all that it holds, with a limit for each.
    pub fn total(&self) -> i64 {
        let mut total: i64 = 0;
        let sprite_0 = self.sprite_0 as i64 % 302;
        total += sprite_0 * 17;
        let panel_1 = self.panel_1 as i64 % 303;
        total += panel_1 * 18;
        let joint_2 = self.joint_2 as i64 % 304;
        total += joint_2 * 19;
        let tile_3 = self.tile_3 as i64 % 305;
        total += tile_3 * 20;
        if total < 0 {
            return -total + 17;
        }
        total
    }

    /// Lets it measure once more, and says whether it had room.
    pub fn measure(&mut self, by: u16) -> bool {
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
pub fn measure_2b5(seed: u64) -> u64 {
    let mut sum: u64 = 0;
    for index in 0..4u64 {
        let mut own = Track2b5::new(seed.wrapping_mul(index + 17));
        if own.measure(6) {
            sum = sum.wrapping_add(own.total() as u64);
        } else {
            sum ^= index << 7;
        }
    }
    sum
}

/// The ways in which a asset can end.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelKind2a6 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_2a6(seed: u64) -> PanelKind2a6 {
    match seed % 5 {
        0 => PanelKind2a6::Empty,
        1 | 2 => PanelKind2a6::Point { x: (seed % 276) as i32, y: 9 - (seed % 7) as i32 },
        3 => PanelKind2a6::Span((seed % 276) as u32, 11),
        _ => PanelKind2a6::Named(format!("sprite {}", seed % 276)),
    }
}

/// How much room it takes.
pub fn room_2a6(kind: &PanelKind2a6) -> u64 {
    match kind {
        PanelKind2a6::Empty => 11,
        PanelKind2a6::Point { x, y } if x > y => (x - y) as u64,
        PanelKind2a6::Point { x, y } => (y - x) as u64 + 9,
        PanelKind2a6::Span(from, count) => u64::from(*from) * u64::from(*count),
        PanelKind2a6::Named(name) => name.len() as u64 * 9,
    }
}

pub fn visit_2a6(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..5 {
        let kind = choose_2a6(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_2a6(&kind);
    }
    sum
}

/// The ways in which a shape can end.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelKind2b7 {
    Empty,
    Point { x: i32, y: i32 },
    Span(u32, u32),
    Named(String),
}

/// Chooses one of them.
pub fn choose_2b7(seed: u64) -> PanelKind2b7 {
    match seed % 5 {
        0 => PanelKind2b7::Empty,
        1 | 2 => PanelKind2b7::Point { x: (seed % 88) as i32, y: 27 - (seed % 7) as i32 },
        3 => PanelKind2b7::Span((seed % 88) as u32, 5),
        _ => PanelKind2b7::Named(format!("curve {}", seed % 88)),
    }
}

/// How much room it takes.
pub fn room_2b7(kind: &PanelKind2b7) -> u64 {
    match kind {
        PanelKind2b7::Empty => 5,
        PanelKind2b7::Point { x, y } if x > y => (x - y) as u64,
        PanelKind2b7::Point { x, y } => (y - x) as u64 + 27,
        PanelKind2b7::Span(from, count) => u64::from(*from) * u64::from(*count),
        PanelKind2b7::Named(name) => name.len() as u64 * 27,
    }
}

pub fn visit_2b7(seed: u64) -> u64 {
    let mut sum = 0u64;
    for index in 0..10 {
        let kind = choose_2b7(seed / (index + 1));
        sum = sum.rotate_left(3) ^ room_2b7(&kind);
    }
    sum
}

/// Turns a brush by a matrix of 3 rows.
pub fn turned_2a8(matrix: &[[f32; 3]; 3], point: [f32; 3]) -> [f32; 3] {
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

pub fn spin_2a8(seed: u64) -> u64 {
    let mut matrix = [[0.0f32; 3]; 3];
    for index in 0..9usize {
        matrix[index / 3][index % 3] = (seed >> index & 15) as f32 * 0.6;
    }
    let mut point = [1.0f32; 3];
    for _ in 0..4 {
        point = turned_2a8(&matrix, point);
    }
    let mut sum = 0.0f64;
    for value in point.iter() {
        sum += f64::from(*value);
    }
    (sum * 16.0) as i64 as u64
}

/// Turns a sound by a matrix of 3 rows.
pub fn turned_2b9(matrix: &[[f32; 3]; 3], point: [f32; 3]) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    for row in 0..3 {
        let mut sum = 0.0f32;
        for column in 0..3 {
            sum += matrix[row][column] * point[column];
        }
        out[row] = sum.max(-3000.0).min(3000.0);
    }
    out
}

pub fn spin_2b9(seed: u64) -> u64 {
    let mut matrix = [[0.0f32; 3]; 3];
    for index in 0..9usize {
        matrix[index / 3][index % 3] = (seed >> index & 15) as f32 * 0.3;
    }
    let mut point = [1.0f32; 3];
    for _ in 0..4 {
        point = turned_2b9(&matrix, point);
    }
    let mut sum = 0.0f64;
    for value in point.iter() {
        sum += f64::from(*value);
    }
    (sum * 16.0) as i64 as u64
}

/// A step that keeps something between two calls.
pub trait Combine2a10 {
    fn step(&mut self, input: u64) -> u64;

    fn name(&self) -> &str {
        "event"
    }
}

pub struct PanelPart2a10A {
    kept: u64,
}

impl Combine2a10 for PanelPart2a10A {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(27) ^ input.wrapping_add(998);
        self.kept
    }

    fn name(&self) -> &str {
        "balance"
    }
}

pub struct TrackPart2a10B {
    kept: u64,
    history: Vec<u32>,
}

impl Combine2a10 for TrackPart2a10B {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(13) ^ input.wrapping_add(676);
        self.history.push((self.kept >> 40) as u32);
        self.kept + self.history.len() as u64
    }
}

pub struct SpritePart2a10C {
    kept: u64,
}

impl Combine2a10 for SpritePart2a10C {
    fn step(&mut self, input: u64) -> u64 {
        self.kept = self.kept.rotate_left(27) ^ input.wrapping_add(699);
        self.kept
    }
}

/// Has all of them take a step, some times.
pub fn drive_2a10(seed: u64) -> u64 {
    let mut steps: Vec<Box<dyn Combine2a10>> = Vec::new();
    steps.push(Box::new(PanelPart2a10A { kept: seed ^ 0 }));
    steps.push(Box::new(TrackPart2a10B { kept: seed ^ 1, history: Vec::new() }));
    steps.push(Box::new(SpritePart2a10C { kept: seed ^ 2 }));
    let mut sum = 0u64;
    for round in 0..5u64 {
        for step in steps.iter_mut() {
            sum = sum.wrapping_add(step.step(round + seed)) ^ step.name().len() as u64;
        }
    }
    sum
}

/// Writes the frame as it is in a file.
fn written_2b11(seed: u64) -> String {
    let mut text = String::from("shape");
    for index in 0..3u64 {
        text.push('/');
        text.push_str(&(seed >> (index * 6) & 551).to_string());
    }
    text
}

/// Reads that. The first word is no number, and an error is the place of the first other one.
fn read_2b11(text: &str) -> Result<Vec<u32>, usize> {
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

fn checked_2b11(text: &str) -> Result<u64, usize> {
    let numbers = read_2b11(text)?;
    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));
    Ok(sum + numbers.len() as u64)
}

pub fn round_trip_2b11(seed: u64) -> u64 {
    match checked_2b11(&written_2b11(seed)) {
        Ok(sum) => sum,
        Err(place) => place as u64,
    }
}

/// Uses all of them.
pub fn run(seed: u64) -> u64 {
    let mut sum = seed;
    sum = sum.rotate_left(1) ^ visit_2a0(seed);
    sum = sum.rotate_left(1) ^ visit_2b1(seed);
    sum = sum.rotate_left(1) ^ count_2a2(seed);
    sum = sum.rotate_left(1) ^ round_trip_2b3(seed);
    sum = sum.rotate_left(1) ^ round_trip_2a4(seed);
    sum = sum.rotate_left(1) ^ measure_2b5(seed);
    sum = sum.rotate_left(1) ^ visit_2a6(seed);
    sum = sum.rotate_left(1) ^ visit_2b7(seed);
    sum = sum.rotate_left(1) ^ spin_2a8(seed);
    sum = sum.rotate_left(1) ^ spin_2b9(seed);
    sum = sum.rotate_left(1) ^ drive_2a10(seed);
    sum = sum.rotate_left(1) ^ round_trip_2b11(seed);
    sum
}
