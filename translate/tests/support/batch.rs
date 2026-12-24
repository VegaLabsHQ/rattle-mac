//! Runs operations on many records of operands, and compares the results with those of reference functions.
//!
//! All operations are in one program, since macOS takes seconds to look at each new executable. It is compiled
//! by both compilers and at two levels, and each of the four has to give the right results.

use super::bodies::Crate;
use super::build::Builder;
use super::encode::{
    Code, constant, copy, function, further, import, indirect, intrinsic, place, rvalue, statement,
    ty, unaligned, unit,
};
use super::{Clang, apple_clang, folder, link, llvm_clang, modules, objects};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// How many records of random operands each operation gets, after those that are chosen.
pub const RANDOM_RECORDS: usize = 10_000;

/// How many operations are compared at once. Each takes the memory of its records, and four processes.
const AT_ONCE: usize = 4;

/// Numbers that look random, but are the same in each run.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Random(seed)
    }

    pub fn word(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    pub fn below(&mut self, count: u64) -> u64 {
        self.word() % count
    }

    /// An integer of this width. Some have few bits set, and some many.
    pub fn bits(&mut self, width: u32) -> u128 {
        let mut wide = || u128::from(self.word()) << 64 | u128::from(self.word());
        let (a, b) = (wide(), wide());
        let mixed = match self.word() % 4 {
            0 => a & b,
            1 => a | b,
            _ => a,
        };
        mixed & (u128::MAX >> (128 - width))
    }
}

/// Writes the operands of a record. The number says which record of the operation it is.
pub type Fill = Box<dyn Fn(&mut Random, usize, &mut [u8]) + Sync>;

/// Writes the right results for some operands.
pub type Expect = Box<dyn Fn(&[u8], &mut [u8]) + Sync>;

/// An operation on operands of some types.
struct Operation {
    name: String,
    function: u64,
    /// How many bytes of operands a record has, and how many of results.
    sizes: [usize; 2],
    /// How many records have chosen operands.
    chosen: usize,
    fill: Fill,
    expect: Expect,
}

/// A program of many operations.
pub struct Batch {
    pub own: Crate,
    operations: Vec<Operation>,
}

/// The body of an operation, which gets the address of its operands and that for its results.
pub struct Record {
    pub it: Builder,
    /// How many bytes of each have been given out.
    sizes: [usize; 2],
}

impl Record {
    pub fn new() -> Self {
        Record {
            it: Builder::new(&[ty::raw(), ty::raw()], ty::unit()),
            sizes: [0, 0],
        }
    }

    fn take(&mut self, side: usize, size: usize) -> Code {
        let by = constant(ty::usize(), self.sizes[side] as u64);
        self.sizes[side] += size;
        let at = place(copy(side as u32), ty::u8(), &[further(by)]);
        self.it.set(ty::raw(), rvalue::address_of(at))
    }

    /// The address of the next operand, which has this many bytes.
    pub fn operand_at(&mut self, size: usize) -> Code {
        self.take(0, size)
    }

    /// The address of the next result.
    pub fn result_at(&mut self, size: usize) -> Code {
        self.take(1, size)
    }

    /// Reads the next operand.
    pub fn operand(&mut self, ty: Code, size: usize) -> Code {
        let at = self.operand_at(size);
        let own = place(at, ty.clone(), &[unaligned()]);
        self.it.set(ty, rvalue::load(own))
    }

    /// Writes the next result.
    pub fn result(&mut self, ty: Code, size: usize, value: Code) {
        let at = self.result_at(size);
        let own = place(at, ty, &[unaligned()]);
        self.it.add(statement::store(own, value));
    }
}

impl Batch {
    pub fn new() -> Self {
        let mut own = Crate::new("batch");
        own.import("chosen", &[], ty::u64());
        own.import("advance", &[], ty::boolean());
        own.import("input", &[], ty::raw());
        own.import("output", &[], ty::raw());
        own.import("window", &[ty::u64(), ty::u64()], ty::raw());
        Batch {
            own,
            operations: Vec::new(),
        }
    }

    /// Adds an operation.
    pub fn add(&mut self, name: String, record: Record, chosen: usize, fill: Fill, expect: Expect) {
        let function = self.own.function(&name, record.it.give(unit()));
        self.operations.push(Operation {
            name,
            function,
            sizes: record.sizes,
            chosen,
            fill,
            expect,
        });
    }

    /// A `main` that runs the chosen operation on each record.
    fn main(&self) -> Builder {
        let mut it = Builder::new(&[], ty::u8());
        let chosen = it.call(ty::u64(), function(import("chosen"), &[]), &[]);
        let pointer = it.variable(ty::non_null());
        let arm = |(number, operation): (usize, &Operation)| {
            let own = rvalue::function_pointer(function(operation.function, &[]));
            (vec![number as u128], vec![statement::assign(pointer, own)])
        };
        let arms: Vec<_> = self.operations.iter().enumerate().map(arm).collect();
        it.add(statement::switch(
            chosen,
            &arms,
            &[statement::unreachable()],
        ));
        let has_more = it.variable(ty::boolean());
        let [from, to] = [0; 2].map(|_| it.variable(ty::raw()));
        let nothing = it.variable(ty::unit());
        let call =
            |target: u32, name: &str| statement::call(target, function(import(name), &[]), &[]);
        let done = [statement::give(constant(ty::u8(), 0))];
        it.add(statement::repeat(&[
            call(has_more, "advance"),
            statement::cond(copy(has_more), &[], &done),
            call(from, "input"),
            call(to, "output"),
            statement::call(nothing, indirect(copy(pointer)), &[copy(from), copy(to)]),
        ]));
        it
    }

    /// Compiles the program in each way, and compares the results of all operations.
    pub fn check(mut self, name: &str) {
        let main = self.main().function;
        self.own.function("main", main);
        let modules = modules(&format!("{name}-ir"), "batch", &[self.own.file()]);
        let folder = folder(&format!("{name}-executables"));
        let mut ways = Vec::new();
        for (compiler, clang) in [("apple", apple_clang as Clang), ("llvm", llvm_clang)] {
            for level in ["-O1", "-O3"] {
                let way = format!("{compiler}{level}");
                let objects = objects(&folder.join(&way), &modules, clang, level);
                let executable = folder.join(format!("{way}-batch"));
                link("batch.c", &objects, level, &executable);
                ways.push((way, executable));
            }
        }

        let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        let compare_some = || {
            let start = |(way, executable): &(String, _)| {
                let mut command = Command::new(executable);
                command.stdin(Stdio::piped()).stdout(Stdio::piped());
                (way.clone(), command.spawn().unwrap())
            };
            let mut running: Vec<(String, Child)> = ways.iter().map(start).collect();
            while wrong.lock().unwrap().len() < 10 {
                let number = next.fetch_add(1, Relaxed);
                let Some(operation) = self.operations.get(number) else {
                    break;
                };
                if let Some(problem) = operation.compare(number, &mut running) {
                    wrong.lock().unwrap().push(problem);
                    // A process that ended early can't be asked again.
                    break;
                }
            }
            for (_, mut child) in running {
                drop(child.stdin.take());
                child.wait().unwrap();
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(compare_some);
            }
        });
        let wrong = wrong.into_inner().unwrap();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert!(next.into_inner() >= self.operations.len());
        println!(
            "{} operations gave the right results in {} ways",
            self.operations.len(),
            ways.len()
        );
    }
}

impl Operation {
    /// What is wrong with the results of these processes, if anything is.
    fn compare(&self, number: usize, running: &mut [(String, Child)]) -> Option<String> {
        let ([from, to], count) = (self.sizes, self.chosen + RANDOM_RECORDS);
        // Each operation has random numbers of its own, whatever others there are.
        let seed = self.name.bytes().fold(1, |seed: u64, byte| {
            (seed ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
        let (mut random, mut input) = (Random::new(seed), vec![0; from * count]);
        let mut expected = vec![0; to * count];
        for (record, own) in input.chunks_mut(from).enumerate() {
            (self.fill)(&mut random, record, own);
        }
        for (own, results) in input.chunks(from).zip(expected.chunks_mut(to)) {
            (self.expect)(own, results);
        }
        let mut results = vec![0; expected.len()];
        for (way, child) in running {
            let mut request = Vec::new();
            for number in [number, count, from, to] {
                request.extend_from_slice(&(number as u64).to_le_bytes());
            }
            let stdin = child.stdin.as_mut().unwrap();
            let sent = stdin
                .write_all(&request)
                .and_then(|()| stdin.write_all(&input));
            let answered =
                sent.and_then(|()| child.stdout.as_mut().unwrap().read_exact(&mut results));
            if answered.is_err() {
                let status = child.wait().unwrap();
                return Some(format!("{} by {way} ended with {status}", self.name));
            }
            if results != expected {
                let is_wrong = |(own, right): (&[u8], &[u8])| own != right;
                let mut all = results.chunks(to).zip(expected.chunks(to));
                let record = all.position(is_wrong).unwrap();
                let (operands, at) = (&input[record * from..][..from], record * to);
                return Some(format!(
                    "{} by {way}: the record {record} with {operands:02x?} gives {:02x?}, but {:02x?} is right",
                    self.name,
                    &results[at..][..to],
                    &expected[at..][..to],
                ));
            }
        }
        None
    }
}

/// The edge of the memory that the program may touch, as this many bytes. The operand says on which side.
pub fn window(it: &mut Builder, is_last: Code, size: usize) -> Code {
    let size = constant(ty::u64(), size as u64);
    it.call(ty::raw(), function(import("window"), &[]), &[is_last, size])
}

/// Copies bytes between places that don't overlap.
pub fn copy_bytes(it: &mut Builder, to: Code, from: Code, size: usize) {
    let nothing = it.variable(ty::unit());
    let operands = [to, from, constant(ty::usize(), size as u64)];
    let op = super::encode::COPY_NONOVERLAPPING;
    it.add(statement::bulk(nothing, op, &operands));
}

/// An address this many bytes further on.
pub fn moved(from: Code, by: Code) -> Code {
    rvalue::intrinsic(intrinsic::offset(), &[from, by])
}
