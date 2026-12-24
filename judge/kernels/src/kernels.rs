//! Loops like those of a game engine, which rustc and the Rattle compiler build from this one source.
//! usage: kernels [NAME [PASSES]]
//! It prints a line for each kernel: its name, the least processor time of its passes in nanoseconds, and a checksum of its results.
//!
//! Every input comes from a fixed seed, so all builds have to print the same checksums, also those of floats. What the two compilers
//! need different code for is in `machine`, and nowhere else.

use machine::{F32x4, thread_nanos};
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::hint::black_box;

/// The vector of four lanes and the clock, as Rattle has them.
#[cfg(feature = "rattle")]
mod machine {
    use std::os::linux::clock_gettime;

    pub type F32x4 = std::simd::Simd<f32, 4>;

    /// The number of the clock in Linux. Our runtime answers with that of macOS.
    const THREAD_CPU: u32 = 3;

    /// The processor time of this thread.
    pub fn thread_nanos() -> u64 {
        let mut time = [0u8; 16];
        assert!(clock_gettime(THREAD_CPU, &mut time) == 0);
        let half = |start: usize| {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&time[start..start + 8]);
            u64::from_le_bytes(bytes)
        };
        half(0) * 1_000_000_000 + half(8)
    }
}

/// The same for rustc, whose stable versions have no `std::simd`.
#[cfg(not(feature = "rattle"))]
mod machine {
    use core::arch::aarch64::{
        float32x4_t, vaddq_f32, vdupq_n_f32, vld1q_f32, vmulq_f32, vst1q_f32,
    };
    use std::ops::{Add, Mul};

    #[derive(Clone, Copy)]
    pub struct F32x4(float32x4_t);

    impl F32x4 {
        #[inline]
        pub fn splat(value: f32) -> Self {
            // SAFETY: every ARM64 processor has these instructions. So it is for all of them here.
            F32x4(unsafe { vdupq_n_f32(value) })
        }

        #[inline]
        pub fn from_slice(slice: &[f32]) -> Self {
            assert!(slice.len() >= 4);
            // SAFETY: the slice has four lanes.
            F32x4(unsafe { vld1q_f32(slice.as_ptr()) })
        }

        #[inline]
        pub fn copy_to_slice(self, slice: &mut [f32]) {
            assert!(slice.len() >= 4);
            // SAFETY: the slice has room for four lanes.
            unsafe { vst1q_f32(slice.as_mut_ptr(), self.0) }
        }
    }

    impl Add for F32x4 {
        type Output = F32x4;

        #[inline]
        fn add(self, other: F32x4) -> F32x4 {
            // SAFETY: as for `splat`
            F32x4(unsafe { vaddq_f32(self.0, other.0) })
        }
    }

    impl Mul for F32x4 {
        type Output = F32x4;

        #[inline]
        fn mul(self, other: F32x4) -> F32x4 {
            // SAFETY: as for `splat`
            F32x4(unsafe { vmulq_f32(self.0, other.0) })
        }
    }

    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }

    /// `CLOCK_THREAD_CPUTIME_ID`
    const THREAD_CPU: u32 = 16;

    /// The processor time of this thread.
    pub fn thread_nanos() -> u64 {
        // SAFETY: it only returns a number.
        unsafe { clock_gettime_nsec_np(THREAD_CPU) }
    }
}

/// Numbers that look random and are the same in every run.
struct Random(u64);

impl Random {
    fn new() -> Self {
        Random(88_172_645_463_325_252)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    /// A number from -1 up to 1.
    fn float(&mut self) -> f32 {
        self.below(2000) as f32 / 1000.0 - 1.0
    }

    fn floats(&mut self, count: usize) -> Vec<f32> {
        let mut all = Vec::with_capacity(count);
        for _ in 0..count {
            all.push(self.float());
        }
        all
    }

    fn numbers(&mut self, count: usize) -> Vec<u64> {
        let mut all = Vec::with_capacity(count);
        for _ in 0..count {
            all.push(self.next());
        }
        all
    }
}

/// The hash of all results of a kernel, bit by bit.
struct Checksum(u64);

impl Checksum {
    fn new() -> Self {
        Checksum(14_695_981_039_346_656_037)
    }

    fn add(&mut self, word: u64) {
        self.0 = (self.0 ^ word).wrapping_mul(1_099_511_628_211);
        self.0 ^= self.0 >> 32;
    }

    fn add_float(&mut self, value: f32) {
        self.add(u64::from(value.to_bits()));
    }

    fn add_floats(&mut self, values: &[f32]) {
        for value in values {
            self.add_float(*value);
        }
    }
}

/// Which kernels to run, and how often.
struct Choice {
    name: Option<String>,
    passes: Option<u32>,
}

/// Runs a kernel in passes and prints its line. `$prepare` makes what a pass changes, and only `$run` is timed.
macro_rules! measure {
    ($choice:expr, $name:expr, $passes:expr, $prepare:expr, $run:expr, $sum:expr) => {{
        let mut least = u64::MAX;
        for _ in 0..$choice.passes.unwrap_or($passes) {
            $prepare;
            let start = thread_nanos();
            $run;
            least = least.min(thread_nanos() - start);
        }
        let mut checksum = Checksum::new();
        $sum(&mut checksum);
        println!("{} {} {:016x}", $name, least, checksum.0);
    }};
}

// ---- Transforms of a tree of nodes, each after its parent

#[derive(Clone, Copy)]
struct Matrix {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    x: f32,
    y: f32,
}

impl Matrix {
    #[inline]
    fn times(&self, own: &Matrix) -> Matrix {
        Matrix {
            a: self.a * own.a + self.c * own.b,
            b: self.b * own.a + self.d * own.b,
            c: self.a * own.c + self.c * own.d,
            d: self.b * own.c + self.d * own.d,
            x: self.a * own.x + self.c * own.y + self.x,
            y: self.b * own.x + self.d * own.y + self.y,
        }
    }
}

const NODES: usize = 100_000;

/// A root is its own parent.
#[inline(never)]
fn propagate(parents: &[u32], local: &[Matrix], world: &mut [Matrix]) {
    for i in 0..local.len() {
        let parent = parents[i] as usize;
        world[i] = if parent == i {
            local[i]
        } else {
            world[parent].times(&local[i])
        };
    }
}

fn local_matrices(random: &mut Random) -> Vec<Matrix> {
    let mut all = Vec::with_capacity(NODES);
    for _ in 0..NODES {
        all.push(Matrix {
            a: 1.0 + random.float() * 0.01,
            b: random.float() * 0.01,
            c: random.float() * 0.01,
            d: 1.0 + random.float() * 0.01,
            x: random.float(),
            y: random.float(),
        });
    }
    all
}

fn transforms(choice: &Choice) {
    let mut random = Random::new();
    let local = local_matrices(&mut random);
    let mut parents = Vec::with_capacity(NODES);
    for i in 0..NODES as u64 {
        let place = i % 50;
        let back = if place < 8 { 1 } else { 8 };
        let parent = if place == 0 {
            i
        } else {
            i - 1 - random.below(back)
        };
        parents.push(parent as u32);
    }
    let mut world = local.clone();
    measure!(
        choice,
        "transforms",
        40,
        (),
        propagate(&parents, &local, &mut world),
        |checksum: &mut Checksum| {
            for m in &world {
                checksum.add_floats(&[m.a, m.b, m.c, m.d, m.x, m.y]);
            }
        }
    );
}

// ---- The corners of sprites

#[derive(Clone, Copy)]
struct Sprite {
    node: u32,
    width: f32,
    height: f32,
    uv: [f32; 4],
    color: u32,
}

#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    color: u32,
}

/// Gives how many vertices there are.
#[inline(never)]
fn write_vertices(world: &[Matrix], all: &[Sprite], out: &mut [Vertex]) -> usize {
    let mut count = 0;
    for sprite in all {
        let m = &world[sprite.node as usize];
        let (w, h) = (sprite.width * 0.5, sprite.height * 0.5);
        let [left, top, right, bottom] = sprite.uv;
        let corners = [
            (-w, -h, left, top),
            (w, -h, right, top),
            (w, h, right, bottom),
            (-w, h, left, bottom),
        ];
        for (x, y, u, v) in corners {
            out[count] = Vertex {
                x: m.a * x + m.c * y + m.x,
                y: m.b * x + m.d * y + m.y,
                u,
                v,
                color: sprite.color,
            };
            count += 1;
        }
    }
    count
}

fn sprites(choice: &Choice) {
    let mut random = Random::new();
    let world = local_matrices(&mut random);
    let mut all = Vec::with_capacity(NODES);
    for _ in 0..NODES {
        all.push(Sprite {
            node: random.below(NODES as u64) as u32,
            width: random.float() + 2.0,
            height: random.float() + 2.0,
            uv: [0.0, 0.25, 0.5, 1.0],
            color: random.next() as u32,
        });
    }
    let empty = Vertex {
        x: 0.0,
        y: 0.0,
        u: 0.0,
        v: 0.0,
        color: 0,
    };
    let mut out = vec![empty; NODES * 4];
    let mut count = 0;
    measure!(
        choice,
        "sprites",
        40,
        (),
        count = write_vertices(&world, &all, &mut out),
        |checksum: &mut Checksum| {
            checksum.add(count as u64);
            for vertex in &out {
                checksum.add_floats(&[vertex.x, vertex.y, vertex.u, vertex.v]);
                checksum.add(u64::from(vertex.color));
            }
        }
    );
}

// ---- Particles, with an array for each field

const PARTICLES: usize = 1_000_000;

#[derive(Clone)]
struct Particles {
    x: Vec<f32>,
    y: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    life: Vec<f32>,
}

/// What a step does to every particle.
#[derive(Clone, Copy)]
struct Motion {
    seconds: f32,
    gravity: f32,
    drag: f32,
}

#[inline(never)]
fn step_particles(all: &mut Particles, motion: Motion) {
    let Motion {
        seconds,
        gravity,
        drag,
    } = motion;
    for i in 0..all.x.len() {
        all.vx[i] = all.vx[i] * drag;
        all.vy[i] = (all.vy[i] + gravity * seconds) * drag;
        all.x[i] += all.vx[i] * seconds;
        all.y[i] += all.vy[i] * seconds;
        all.life[i] += -seconds;
    }
}

/// The same with vectors. The number of particles is a multiple of four.
#[inline(never)]
fn step_particle_lanes(all: &mut Particles, motion: Motion) {
    let seconds = F32x4::splat(motion.seconds);
    let pull = F32x4::splat(motion.gravity * motion.seconds);
    let drag = F32x4::splat(motion.drag);
    let age = F32x4::splat(-motion.seconds);
    let mut i = 0;
    while i < all.x.len() {
        let lanes = i..i + 4;
        let vx = F32x4::from_slice(&all.vx[lanes.clone()]) * drag;
        let vy = (F32x4::from_slice(&all.vy[lanes.clone()]) + pull) * drag;
        let x = F32x4::from_slice(&all.x[lanes.clone()]) + vx * seconds;
        let y = F32x4::from_slice(&all.y[lanes.clone()]) + vy * seconds;
        let life = F32x4::from_slice(&all.life[lanes.clone()]) + age;
        vx.copy_to_slice(&mut all.vx[lanes.clone()]);
        vy.copy_to_slice(&mut all.vy[lanes.clone()]);
        x.copy_to_slice(&mut all.x[lanes.clone()]);
        y.copy_to_slice(&mut all.y[lanes.clone()]);
        life.copy_to_slice(&mut all.life[lanes]);
        i += 4;
    }
}

fn particles(choice: &Choice, name: &str, step: fn(&mut Particles, Motion)) {
    let mut random = Random::new();
    let first = Particles {
        x: random.floats(PARTICLES),
        y: random.floats(PARTICLES),
        vx: random.floats(PARTICLES),
        vy: random.floats(PARTICLES),
        life: random.floats(PARTICLES),
    };
    let motion = black_box(Motion {
        seconds: 0.016,
        gravity: -9.8,
        drag: 0.99,
    });
    let mut all = first.clone();
    measure!(
        choice,
        name,
        20,
        all = first.clone(),
        step(&mut all, motion),
        |checksum: &mut Checksum| {
            for values in [&all.x, &all.y, &all.vx, &all.vy, &all.life] {
                checksum.add_floats(values);
            }
        }
    );
}

// ---- Sorting

const KEYS: usize = 1_000_000;

#[inline(never)]
fn sort_keys(keys: &mut [u64]) {
    keys.sort_unstable();
}

fn sort(choice: &Choice) {
    let first = Random::new().numbers(KEYS);
    let mut keys = first.clone();
    measure!(
        choice,
        "sort",
        4,
        keys = first.clone(),
        sort_keys(&mut keys),
        |checksum: &mut Checksum| {
            for key in &keys {
                checksum.add(*key);
            }
        }
    );
}

// ---- Loops over bytes

const TEXT: usize = 64 << 20;

/// What the text is made of. There are 64, so six random bits pick one.
const LETTERS: &[u8; 64] = b"\n\n\t          abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXY";

fn text() -> Vec<u8> {
    let mut random = Random::new();
    let mut all = Vec::with_capacity(TEXT);
    while all.len() < TEXT {
        let mut bits = random.next();
        for _ in 0..8 {
            all.push(LETTERS[(bits & 63) as usize]);
            bits >>= 6;
        }
    }
    all
}

#[inline(never)]
fn count_words(text: &[u8]) -> u32 {
    let (mut words, mut is_inside) = (0, false);
    for &byte in text {
        let is_blank = byte == b' ' || byte == b'\n' || byte == b'\t';
        if !is_blank && !is_inside {
            words += 1;
        }
        is_inside = !is_blank;
    }
    words
}

#[inline(never)]
fn count_lines(text: &[u8]) -> usize {
    text.iter().filter(|byte| **byte == b'\n').count()
}

#[inline(never)]
fn hash_bytes(text: &[u8]) -> u64 {
    let mut hash = 14_695_981_039_346_656_037u64;
    let mut i = 0;
    while i < text.len() {
        hash = (hash ^ u64::from(text[i])).wrapping_mul(1_099_511_628_211);
        i += 1;
    }
    hash
}

fn bytes(choice: &Choice, name: &str, passes: u32, kernel: fn(&[u8]) -> u64) {
    let text = text();
    let mut result = 0;
    measure!(
        choice,
        name,
        passes,
        (),
        result = kernel(&text),
        |checksum: &mut Checksum| checksum.add(result)
    );
}

// ---- Maps

const ENTRIES: usize = 1_000_000;

/// Hashes a key for both compilers alike. By default, Rust's map has SipHash and Rattle's has a faster hash, so comparing them would
/// tell little about the code of the maps.
#[derive(Clone, Copy, Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    #[inline]
    fn write_u64(&mut self, key: u64) {
        let product = u128::from(self.0 ^ key) * 0x9e37_79b9_7f4a_7c15;
        self.0 = (product >> 64) as u64 ^ product as u64;
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Puts the keys into a new map, and then looks for each key and for as many that aren't there.
#[inline(never)]
fn use_hash_map(keys: &[u64], missing: &[u64]) -> (usize, u64) {
    let mut map: HashMap<u64, u64, BuildHasherDefault<KeyHasher>> = HashMap::default();
    for (i, key) in keys.iter().enumerate() {
        map.insert(*key, i as u64);
    }
    let mut sum = 0u64;
    for (key, other) in keys.iter().zip(missing) {
        sum = sum.wrapping_mul(31).wrapping_add(*map.get(key).unwrap());
        if map.contains_key(other) {
            sum = sum.wrapping_add(1);
        }
    }
    (map.len(), sum)
}

#[inline(never)]
fn use_btree_map(keys: &[u64], missing: &[u64]) -> (usize, u64) {
    let mut map: BTreeMap<u64, u64> = BTreeMap::new();
    for (i, key) in keys.iter().enumerate() {
        map.insert(*key, i as u64);
    }
    let mut sum = 0u64;
    for (key, other) in keys.iter().zip(missing) {
        sum = sum.wrapping_mul(31).wrapping_add(*map.get(key).unwrap());
        if map.contains_key(other) {
            sum = sum.wrapping_add(1);
        }
    }
    (map.len(), sum)
}

fn maps(choice: &Choice, name: &str, passes: u32, kernel: fn(&[u64], &[u64]) -> (usize, u64)) {
    let mut random = Random::new();
    let keys = random.numbers(ENTRIES);
    let missing = random.numbers(ENTRIES);
    let mut result = (0, 0);
    measure!(
        choice,
        name,
        passes,
        (),
        result = kernel(&keys, &missing),
        |checksum: &mut Checksum| {
            checksum.add(result.0 as u64);
            checksum.add(result.1);
        }
    );
}

// ---- A chain of products

type Matrix4 = [[f32; 4]; 4];

const PRODUCTS: usize = 20_000;

#[inline]
fn times4(a: &Matrix4, b: &Matrix4) -> Matrix4 {
    let mut product = [[0.0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[i][k] * b[k][j];
            }
            product[i][j] = sum;
        }
    }
    product
}

/// Replaces each matrix by the product of all up to it.
#[inline(never)]
fn multiply_chain(all: &mut [Matrix4]) {
    for i in 1..all.len() {
        all[i] = times4(&all[i - 1], &all[i]);
    }
}

fn matrices(choice: &Choice) {
    let mut random = Random::new();
    let mut first = Vec::with_capacity(PRODUCTS);
    for _ in 0..PRODUCTS {
        let mut matrix = [[0.0f32; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                let base = if i == j { 1.0 } else { 0.0 };
                matrix[i][j] = base + random.float() * 0.001;
            }
        }
        first.push(matrix);
    }
    let mut all = first.clone();
    measure!(
        choice,
        "mat4",
        60,
        all = first.clone(),
        multiply_chain(&mut all),
        |checksum: &mut Checksum| {
            for matrix in &all {
                for row in matrix {
                    checksum.add_floats(row);
                }
            }
        }
    );
}

// ---- An interpreter with a stack

#[derive(Clone, Copy)]
enum Op {
    Push(i32),
    Add,
    Sub,
    Mul,
    Dup,
    Swap,
    Load(u16),
    Store(u16),
    Jump(u16),
    JumpIf(u16),
    Less,
    And,
    Or,
    Xor,
    Shl,
    Halt,
}

struct Machine<'a> {
    code: &'a [Op],
    stack: &'a mut [i32],
    variables: &'a mut [i32],
    /// How much of the stack is in use
    top: usize,
}

impl Machine<'_> {
    #[inline]
    fn push(&mut self, value: i32) {
        self.stack[self.top] = value;
        self.top += 1;
    }

    #[inline]
    fn pop(&mut self) -> i32 {
        self.top -= 1;
        self.stack[self.top]
    }

    #[inline]
    fn both(&mut self, operation: impl Fn(i32, i32) -> i32) {
        let second = self.pop();
        let first = self.pop();
        self.push(operation(first, second));
    }

    /// Runs to the end and gives how many instructions that took.
    #[inline(never)]
    fn run(&mut self) -> u64 {
        let (mut next, mut steps) = (0usize, 0u64);
        loop {
            steps += 1;
            let op = self.code[next];
            next += 1;
            match op {
                Op::Push(value) => self.push(value),
                Op::Add => self.both(|a, b| a.wrapping_add(b)),
                Op::Sub => self.both(|a, b| a.wrapping_sub(b)),
                Op::Mul => self.both(|a, b| a.wrapping_mul(b)),
                Op::Dup => {
                    let value = self.pop();
                    self.push(value);
                    self.push(value);
                }
                Op::Swap => {
                    let second = self.pop();
                    let first = self.pop();
                    self.push(second);
                    self.push(first);
                }
                Op::Load(index) => self.push(self.variables[index as usize]),
                Op::Store(index) => {
                    let value = self.pop();
                    self.variables[index as usize] = value;
                }
                Op::Jump(target) => next = target as usize,
                Op::JumpIf(target) => {
                    if self.pop() != 0 {
                        next = target as usize;
                    }
                }
                Op::Less => self.both(|a, b| i32::from(a < b)),
                Op::And => self.both(|a, b| a & b),
                Op::Or => self.both(|a, b| a | b),
                Op::Xor => self.both(|a, b| a ^ b),
                Op::Shl => self.both(|a, b| a.wrapping_shl(b as u32)),
                Op::Halt => return steps,
            }
        }
    }
}

/// Its program has each instruction, and counts the variable 0 down from this.
const LOOPS: i32 = 500_000;

fn interpreter(choice: &Choice) {
    let code = [
        Op::Push(LOOPS),
        Op::Store(0),
        Op::Push(1),
        Op::Store(1),
        // The loop: v1 = v1 * 31 + v0, and v1 ^= v1 << 3
        Op::Load(1),
        Op::Push(31),
        Op::Mul,
        Op::Load(0),
        Op::Add,
        Op::Dup,
        Op::Push(3),
        Op::Shl,
        Op::Xor,
        Op::Store(1),
        // v2 = (v2 | (v0 & 5)) - v1
        Op::Load(2),
        Op::Load(0),
        Op::Push(5),
        Op::And,
        Op::Or,
        Op::Load(1),
        Op::Sub,
        Op::Store(2),
        // v0 -= 1, and leave if v0 < 1
        Op::Push(1),
        Op::Load(0),
        Op::Swap,
        Op::Sub,
        Op::Dup,
        Op::Store(0),
        Op::Push(1),
        Op::Less,
        Op::JumpIf(32),
        Op::Jump(4),
        Op::Halt,
    ];
    let mut stack = vec![0; 64];
    let mut variables = vec![0; 8];
    let mut steps = 0;
    measure!(
        choice,
        "interpreter",
        5,
        variables.fill(0),
        steps = Machine {
            code: black_box(&code),
            stack: &mut stack,
            variables: &mut variables,
            top: 0,
        }
        .run(),
        |checksum: &mut Checksum| {
            checksum.add(steps);
            for value in &variables {
                checksum.add(u64::from(*value as u32));
            }
        }
    );
}

// ---- Calls of methods of which only the value knows the type

trait Shape {
    fn area(&self, scale: f32) -> f32;
}

struct Disc(f32);
struct Rectangle(f32, f32);
struct Triangle(f32, f32);

impl Shape for Disc {
    fn area(&self, scale: f32) -> f32 {
        self.0 * self.0 * 3.14 * scale
    }
}

impl Shape for Rectangle {
    fn area(&self, scale: f32) -> f32 {
        self.0 * self.1 * scale
    }
}

impl Shape for Triangle {
    fn area(&self, scale: f32) -> f32 {
        self.0 * self.1 * 0.5 + scale
    }
}

const SHAPES: usize = 1000;

#[inline(never)]
fn sum_areas(all: &[Box<dyn Shape>], scale: f32) -> f32 {
    let mut sum = 0.0;
    for shape in all {
        sum += shape.area(scale);
    }
    sum
}

fn dynamic_calls(choice: &Choice) {
    let mut random = Random::new();
    let mut all: Vec<Box<dyn Shape>> = Vec::with_capacity(SHAPES);
    for _ in 0..SHAPES {
        let (width, height) = (random.float(), random.float());
        all.push(match random.below(3) {
            0 => Box::new(Disc(width)),
            1 => Box::new(Rectangle(width, height)),
            _ => Box::new(Triangle(width, height)),
        });
    }
    let mut sums = vec![0.0f32; 1000];
    measure!(
        choice,
        "dyn",
        10,
        (),
        for (i, sum) in sums.iter_mut().enumerate() {
            *sum = sum_areas(&all, i as f32 * 0.001);
        },
        |checksum: &mut Checksum| checksum.add_floats(&sums)
    );
}

/// Every kernel by its name, in the order in which they run.
const KERNELS: [(&str, fn(&Choice)); 13] = [
    ("transforms", transforms),
    ("sprites", sprites),
    ("particles", |choice| {
        particles(choice, "particles", step_particles)
    }),
    ("particle_lanes", |choice| {
        particles(choice, "particle_lanes", step_particle_lanes)
    }),
    ("sort", sort),
    ("words", |choice| {
        bytes(choice, "words", 3, |text| u64::from(count_words(text)))
    }),
    ("lines", |choice| {
        bytes(choice, "lines", 5, |text| count_lines(text) as u64)
    }),
    ("fnv", |choice| bytes(choice, "fnv", 2, hash_bytes)),
    ("hash_map", |choice| {
        maps(choice, "hash_map", 2, use_hash_map)
    }),
    ("btree_map", |choice| {
        maps(choice, "btree_map", 1, use_btree_map)
    }),
    ("mat4", matrices),
    ("interpreter", interpreter),
    ("dyn", dynamic_calls),
];

fn main() {
    let mut arguments = std::env::args().skip(1);
    let choice = Choice {
        name: arguments.next(),
        passes: arguments.next().map(|count| count.parse().unwrap()),
    };
    let mut has_run = false;
    for (name, kernel) in KERNELS {
        if choice.name.as_ref().is_none_or(|own| own == name) {
            kernel(&choice);
            has_run = true;
        }
    }
    assert!(has_run, "no kernel has this name");
}
