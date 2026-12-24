//! Runs small programs of atomic accesses very many times on all cores, and prints how often each outcome came.
//! usage: litmus SECONDS PAIRS QUADS NOISE [FILE]
//!
//! PAIRS groups of two threads and QUADS groups of four run the programs that have so many, and NOISE more threads keep the memory busy. FILE has a line `NAME WEIGHT` for each
//! program to run, where a program with twice the weight gets twice the time. Without it, all run equally long.
//!
//! A line of the output is `NAME COUNT OUTCOME=COUNT...`. An outcome is the digits of `shapes`, the first of them last.
//!
//! With the feature `model`, the program takes no arguments and runs in the official interpreter, whose schedule and choice of what
//! an atomic access reads are random. Then its outcomes are those that the official semantics allows.

mod shapes;

use shapes::{
    Add, AddNothing, Compare, CrossedWrites, Dekker, Exchange, Fences, Get, IndependentReads, Load, LoadBuffering, Lock, MessagePassing,
    Order, OtherWords, Paired, PlainMessage, Put, ReadCoherence, Shape, Store, StoreBuffering, Swap, Total, Variables, Word,
    WriteCoherence,
};
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const IN_MODEL: bool = cfg!(feature = "model");

/// The only shape that the model runs. It can't be told more, and one takes long enough.
const MODELED: Option<&str> = option_env!("LITMUS_SHAPE");

/// How many instances of a program run in a round. It is a power of two. The threads of the model drift apart in a long round.
const INSTANCES: usize = if IN_MODEL { 2 } else { 512 };

/// How many variables an instance has.
const VARIABLES: usize = 4;

const LINES: usize = INSTANCES * VARIABLES;

/// How long a group runs a program of the weight 1 before it takes the next.
const SLICE: Duration = Duration::from_millis(10);

/// How many rounds the model runs of each program.
const MODEL_ROUNDS: usize = 600;

const MOST_THREADS: usize = 4;

/// How many instances go by the clock before the threads wait for each other again. When macOS stops one of them for a while, it is behind
/// until then.
const BLOCK: usize = 16;

/// The least time from one instance to the next, and the time until the first one, in ticks of 1/24 microsecond. An instance takes much less
/// than the 2 microseconds, but only if all threads have ended the one before do they start together. The controls go wrong a hundred
/// times as often with these as with a tenth of them.
const PACE: u64 = 48;
const START: u64 = 24;

/// How many outcomes four digits have.
const OUTCOMES: usize = 256;

/// The memory that the noise is about: more than the second-level cache has.
const NOISE_LINES: usize = 1 << 18;

/// Larger than what a processor fetches ahead, or keeps to itself, at once.
#[repr(align(128))]
struct Line(UnsafeCell<[u64; 16]>);

unsafe impl Sync for Line {}

impl Line {
    fn new() -> Self {
        Line(UnsafeCell::new([0; 16]))
    }

    fn word(&self) -> *mut u64 {
        self.0.get() as *mut u64
    }
}

// ---- What the harness orders its own accesses with

#[cfg(not(feature = "model"))]
fn barrier() {
    unsafe extern "C" {
        /// `parts/strong.c`
        fn judge_barrier();
    }
    unsafe { judge_barrier() };
}

#[cfg(feature = "model")]
fn barrier() {}

/// The time on the clock that all cores share.
#[cfg(not(feature = "model"))]
#[inline(always)]
fn ticks() -> u64 {
    unsafe extern "C" {
        /// `parts/strong.c`
        fn judge_ticks() -> u64;
    }
    unsafe { judge_ticks() }
}

#[cfg(feature = "model")]
fn ticks() -> u64 {
    0
}

/// Where the threads of a group wait for each other. In the controls, only the barriers order anything.
struct Gate {
    arrived: AtomicUsize,
    turn: AtomicUsize,
    /// When the threads go on together, if they go by the clock
    start: AtomicU64,
}

impl Gate {
    fn new() -> Self {
        Gate { arrived: AtomicUsize::new(0), turn: AtomicUsize::new(0), start: AtomicU64::new(0) }
    }

    /// Waits for all threads, and gives a time soon after the last one came.
    fn pass(&self, threads: usize) -> u64 {
        barrier();
        let turn = self.turn.load(Ordering::Acquire);
        barrier();
        if self.arrived.fetch_add(1, Ordering::AcqRel) + 1 == threads {
            self.arrived.store(0, Ordering::Release);
            self.start.store(ticks() + START, Ordering::Release);
            barrier();
            self.turn.store(turn.wrapping_add(1), Ordering::Release);
        } else {
            let mut waited = 0u32;
            while self.turn.load(Ordering::Acquire) == turn {
                waited += 1;
                if waited % 4096 == 0 { thread::yield_now() } else { std::hint::spin_loop() }
            }
        }
        barrier();
        self.start.load(Ordering::Acquire)
    }
}

/// Numbers that look random.
struct Random(u64);

impl Random {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize
    }
}

// ---- A round

/// Where the variables are in a round, and how each thread goes through the instances.
#[derive(Clone, Copy)]
struct Layout {
    /// An odd number, so that each variable of each instance has a line of its own
    factor: usize,
    offset: usize,
    /// If this isn't 0, all threads start an instance together, and the next one so many ticks later. Then their accesses come within a
    /// few nanoseconds of each other. If it is 0, each goes on as fast as it can. Then its accesses pile up, and overtake each other
    /// more often.
    pace: u64,
    /// How long each thread waits: before each instance if there is a pace, and otherwise before the first one
    delays: [usize; MOST_THREADS],
    is_backward: [bool; MOST_THREADS],
}

impl Layout {
    fn new() -> Self {
        Layout { factor: 1, offset: 0, pace: 0, delays: [0; MOST_THREADS], is_backward: [false; MOST_THREADS] }
    }

    fn random(random: &mut Random, threads: usize) -> Self {
        let mut layout = Layout::new();
        layout.factor = random.next() | 1;
        layout.offset = random.next();
        let is_paced = !IN_MODEL && random.next() % 4 != 0;
        if is_paced {
            layout.pace = PACE * (random.next() % 3 + 1) as u64;
        }
        // Four threads show the wrong order only if their accesses come in one certain sequence, which needs more room.
        for thread in 0..MOST_THREADS {
            layout.delays[thread] = random.next() % if IN_MODEL { 4 } else if !is_paced { 128 } else if threads == 2 { 48 } else { 200 };
            layout.is_backward[thread] = !is_paced && random.next() % 4 == 0;
        }
        layout
    }

    #[inline(always)]
    fn line(&self, instance: usize, variable: usize) -> usize {
        (instance * VARIABLES + variable).wrapping_mul(self.factor).wrapping_add(self.offset) % LINES
    }
}

/// What the threads of a group share. Its first thread writes the plain cells while the others wait at the gate.
struct Group {
    lines: Vec<Line>,
    /// What each thread has read in each instance
    parts: Vec<Vec<Line>>,
    gate: Gate,
    layout: UnsafeCell<Layout>,
    /// The program that runs, or none once the time is over. The leader writes this between programs.
    program: UnsafeCell<Option<usize>>,
    /// Whether this was the program's last round. The leader writes this at the end of each.
    is_last: UnsafeCell<bool>,
    /// The leader's counts of the instances of each outcome, for each program
    counts: UnsafeCell<Vec<[u64; OUTCOMES]>>,
    /// Which programs it runs: those of so many threads
    threads: usize,
}

unsafe impl Sync for Group {}

fn lines(count: usize) -> Vec<Line> {
    (0..count).map(|_| Line::new()).collect()
}

impl Group {
    fn new(threads: usize, programs: usize) -> Self {
        Group {
            lines: lines(LINES),
            parts: (0..threads).map(|_| lines(INSTANCES.div_ceil(PARTS))).collect(),
            gate: Gate::new(),
            layout: UnsafeCell::new(Layout::new()),
            program: UnsafeCell::new(None),
            is_last: UnsafeCell::new(false),
            counts: UnsafeCell::new((0..programs).map(|_| [0; OUTCOMES]).collect()),
            threads,
        }
    }

    #[inline(always)]
    fn part(&self, thread: usize, instance: usize) -> *mut u8 {
        unsafe { (self.parts[thread][instance / PARTS].word() as *mut u8).add(instance % PARTS) }
    }
}

/// How many instances have their parts in a line.
const PARTS: usize = 128;

/// Runs all instances of a program on one of its threads.
fn sweep<S: Shape, const THREAD: usize, W: Word, P: Put, G: Get, O: Order>(group: &Group) {
    let layout = unsafe { *group.layout.get() };
    let (delay, is_backward) = (layout.delays[THREAD], layout.is_backward[THREAD]);
    if layout.pace == 0 {
        for _ in 0..delay {
            std::hint::spin_loop();
        }
    }
    let mut start = 0;
    for step in 0..INSTANCES {
        if layout.pace != 0 {
            if step % BLOCK == 0 {
                start = group.gate.pass(S::THREADS);
            }
            while ticks() < start + (step % BLOCK) as u64 * layout.pace {}
            for count in 0..delay {
                std::hint::black_box(count);
            }
        }
        let instance = if is_backward { INSTANCES - 1 - step } else { step };
        let word = |variable: usize| unsafe { &*(group.lines[layout.line(instance, variable)].word() as *const W) };
        let it = Variables {
            x: word(0),
            y: word(1),
            z: word(2),
            plain: unsafe { &*(group.lines[layout.line(instance, 3)].word() as *const UnsafeCell<u64>) },
        };
        let part = S::play::<THREAD, W, P, G, O>(&it);
        unsafe { *group.part(THREAD, instance) = part };
    }
}

fn sweep_as<S: Shape, W: Word, P: Put, G: Get, O: Order>(group: &Group, thread: usize) {
    match thread {
        0 => sweep::<S, 0, W, P, G, O>(group),
        1 => sweep::<S, 1, W, P, G, O>(group),
        2 if S::THREADS > 2 => sweep::<S, 2, W, P, G, O>(group),
        3 if S::THREADS > 2 => sweep::<S, 3, W, P, G, O>(group),
        _ => unreachable!(),
    }
}

/// The digit that is at last in a variable.
fn last<W: Word>(group: &Group, layout: &Layout, instance: usize, variable: usize) -> u8 {
    unsafe { &*(group.lines[layout.line(instance, variable)].word() as *const W) }.load(Ordering::Acquire)
}

/// Counts the outcomes of a round, after all threads have ended it.
fn count<S: Shape, W: Word>(group: &Group, layout: &Layout, counts: &mut [u64; OUTCOMES]) {
    for instance in 0..INSTANCES {
        let mut outcome = S::end(
            last::<W>(group, layout, instance, 0),
            last::<W>(group, layout, instance, 1),
            last::<AtomicU64>(group, layout, instance, 3),
        );
        for thread in 0..S::THREADS {
            outcome |= unsafe { *group.part(thread, instance) };
        }
        counts[outcome as usize] += 1;
    }
}

// ---- All programs

struct Program {
    name: String,
    threads: usize,
    weight: u32,
    sweep: fn(&Group, usize),
    count: fn(&Group, &Layout, &mut [u64; OUTCOMES]),
}

fn with_order<S: Shape, W: Word, P: Put, G: Get, O: Order>(all: &mut Vec<Program>, width: &str) {
    let access = if S::GETS { format!("{}-{}", P::NAME, G::NAME) } else { String::from(P::NAME) };
    all.push(Program {
        name: format!("{}/{width}/{access}/{}", S::NAME, O::NAME),
        threads: S::THREADS,
        weight: 1,
        sweep: sweep_as::<S, W, P, G, O>,
        count: count::<S, W>,
    });
}

fn with_get<S: Shape, W: Word, P: Put, G: Get>(all: &mut Vec<Program>, width: &str) {
    if S::PAIRED {
        with_order::<S, W, P, G, Paired>(all, width);
    }
    if S::TOTAL {
        with_order::<S, W, P, G, Total>(all, width);
    }
}

fn with_put<S: Shape, W: Word, P: Put>(all: &mut Vec<Program>, width: &str) {
    with_get::<S, W, P, Load>(all, width);
    if S::GETS {
        with_get::<S, W, P, Compare>(all, width);
        with_get::<S, W, P, AddNothing>(all, width);
    }
}

fn with_word<S: Shape, W: Word>(all: &mut Vec<Program>, width: &str) {
    with_put::<S, W, Store>(all, width);
    with_put::<S, W, Swap>(all, width);
    with_put::<S, W, Exchange>(all, width);
    with_put::<S, W, Add>(all, width);
}

fn with_shape<S: Shape>(all: &mut Vec<Program>) {
    // The width of a word changes nothing in the semantics, so the model has one.
    if IN_MODEL {
        if MODELED != Some(S::NAME) {
            return;
        }
    } else {
        with_word::<S, AtomicU8>(all, "u8");
        with_word::<S, AtomicU16>(all, "u16");
        with_word::<S, AtomicU64>(all, "u64");
    }
    with_word::<S, AtomicU32>(all, "u32");
}

fn programs() -> Vec<Program> {
    let mut all = Vec::new();
    with_shape::<MessagePassing>(&mut all);
    with_shape::<PlainMessage>(&mut all);
    with_shape::<StoreBuffering>(&mut all);
    with_shape::<Fences>(&mut all);
    with_shape::<LoadBuffering>(&mut all);
    with_shape::<IndependentReads>(&mut all);
    with_shape::<CrossedWrites>(&mut all);
    with_shape::<ReadCoherence>(&mut all);
    with_shape::<WriteCoherence>(&mut all);
    with_shape::<Lock>(&mut all);
    with_shape::<Dekker>(&mut all);
    with_shape::<OtherWords>(&mut all);
    all
}

// ---- Groups of threads

/// Runs rounds of a program until it has had its time.
fn lead(group: &Group, program: &Program, counts: &mut [u64; OUTCOMES], random: &mut Random, end: Instant) {
    let mut rounds = 0;
    loop {
        for line in &group.lines {
            unsafe { *line.word() = 0 };
        }
        let layout = Layout::random(random, program.threads);
        unsafe { *group.layout.get() = layout };
        group.gate.pass(program.threads);
        (program.sweep)(group, 0);
        group.gate.pass(program.threads);
        (program.count)(group, &layout, counts);
        rounds += 1;
        let is_last = if IN_MODEL { rounds == MODEL_ROUNDS } else { rounds % 8 == 0 && Instant::now() >= end };
        unsafe { *group.is_last.get() = is_last };
        group.gate.pass(program.threads);
        if is_last {
            return;
        }
    }
}

/// What the first thread of a group does: it takes programs until the time is over.
fn run_leader(group: &Group, programs: &[Program], next: &AtomicUsize, end: Instant, seed: u64) {
    let mut random = Random(seed);
    let own: Vec<usize> = (0..programs.len()).filter(|&it| programs[it].threads == group.threads && programs[it].weight > 0).collect();
    let counts = unsafe { &mut *group.counts.get() };
    let mut taken = 0;
    loop {
        let turn = next.fetch_add(1, Ordering::Relaxed);
        taken += 1;
        let is_over = own.is_empty() || if IN_MODEL { taken > own.len() } else { Instant::now() >= end };
        let index = if is_over { None } else { Some(own[turn % own.len()]) };
        unsafe { *group.program.get() = index };
        group.gate.pass(group.threads);
        let Some(index) = index else {
            return;
        };
        let slice = (Instant::now() + SLICE * programs[index].weight).min(end);
        lead(group, &programs[index], &mut counts[index], &mut random, slice);
    }
}

/// What every other thread of a group does.
fn follow(group: &Group, programs: &[Program], thread: usize) {
    loop {
        group.gate.pass(group.threads);
        let Some(index) = (unsafe { *group.program.get() }) else {
            return;
        };
        loop {
            group.gate.pass(group.threads);
            (programs[index].sweep)(group, thread);
            group.gate.pass(group.threads);
            group.gate.pass(group.threads);
            if unsafe { *group.is_last.get() } {
                break;
            }
        }
    }
}

/// Keeps the caches and the paths to memory busy.
fn make_noise(is_over: &AtomicBool, lines: &[Line], seed: u64) {
    let mut random = Random(seed);
    while !is_over.load(Ordering::Relaxed) {
        for _ in 0..4096 {
            let word = unsafe { &*(lines[random.next() % lines.len()].word() as *const AtomicU64) };
            word.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Gives each program its weight from a file, and 0 to those that aren't there.
fn read_weights(programs: &mut [Program], path: &str) {
    for program in programs.iter_mut() {
        program.weight = 0;
    }
    for line in std::fs::read_to_string(path).expect("the file with the weights").lines() {
        let (name, weight) = line.split_once(' ').expect("a name and a weight");
        let program = programs.iter_mut().find(|program| program.name == name).expect("the name of a program");
        program.weight = weight.parse().expect("a weight");
    }
}

fn main() {
    let words: Vec<String> = std::env::args().collect();
    let number = |index: usize| words.get(index).and_then(|word| word.parse::<usize>().ok());
    let mut programs = programs();
    if let Some(path) = words.get(5) {
        read_weights(&mut programs, path);
    }
    let (seconds, pairs, quads, noise) = if IN_MODEL {
        (0, 1, 1, 0)
    } else {
        let usage = "usage: litmus SECONDS PAIRS QUADS NOISE [FILE]";
        (number(1).expect(usage), number(2).expect(usage), number(3).expect(usage), number(4).expect(usage))
    };
    let mut all: Vec<Group> = Vec::new();
    for (threads, groups) in [(2, pairs), (4, quads)] {
        if programs.iter().any(|it| it.threads == threads && it.weight > 0) {
            all.extend((0..groups).map(|_| Group::new(threads, programs.len())));
        }
    }
    // Each run starts at another program and with other layouts, since a short one may end before the last program.
    let seed = ticks();
    let next = [AtomicUsize::new(seed as usize), AtomicUsize::new(seed as usize)];
    let is_over = AtomicBool::new(false);
    let noisy = lines(if noise > 0 { NOISE_LINES } else { 0 });
    let end = Instant::now() + Duration::from_secs(seconds as u64);
    thread::scope(|scope| {
        let (programs, all, next, is_over, noisy) = (&programs, &all, &next, &is_over, &noisy);
        let mut leaders = Vec::new();
        for (index, group) in all.iter().enumerate() {
            let next = &next[if group.threads == 2 { 0 } else { 1 }];
            leaders.push(scope.spawn(move || run_leader(group, programs, next, end, seed ^ (index as u64 * 0x9e37_79b9 + 88_172_645_463_325_252))));
            for thread in 1..group.threads {
                scope.spawn(move || follow(group, programs, thread));
            }
        }
        for index in 0..noise {
            scope.spawn(move || make_noise(is_over, noisy, index as u64 + 362_436_069));
        }
        for leader in leaders {
            leader.join().expect("no thread panics");
        }
        is_over.store(true, Ordering::Relaxed);
    });
    barrier();
    for (index, program) in programs.iter().enumerate() {
        let mut sums = [0u64; OUTCOMES];
        for group in &all {
            for (sum, count) in sums.iter_mut().zip(unsafe { &(&*group.counts.get())[index] }) {
                *sum += *count;
            }
        }
        let total: u64 = sums.iter().sum();
        let mut line = format!("{} {total}", program.name);
        for (outcome, count) in sums.iter().enumerate() {
            if *count > 0 {
                line.push_str(&format!(" {}{}{}{}={count}", outcome >> 6, outcome >> 4 & 3, outcome >> 2 & 3, outcome & 3));
            }
        }
        println!("{line}");
    }
}
