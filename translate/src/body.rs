// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! The bodies of functions.

mod foreign;
mod vectors;

use crate::arith::{T, U32, U64, constant, float_result, ll};
use crate::debug::Position;
use crate::emit::{Definition, Kind, Leaf, Pass, Unit, words_type};
use crate::facts::Fact;
use crate::file::Defined;
use crate::folds::Early;
use crate::mir::{
    BinaryOp, Body, BulkOp, Entry, Function, FunctionRef, GenericArg, IntTy, Intrinsic, ItemId,
    Local, Operand, Ordering, Place, Projection, Rvalue, Statement, Term, Ty,
};
use crate::names::TOO_DEEP;
use crate::references::Borrowed;
use crate::tables::{ConstantAt, Use, word_of_constant, word_of_number, word_of_part};
use crate::types::{C, Env, Known, Lack, Layout, Parts, refused};
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::fmt::{Display, Write};
use std::ops::Range;

/// A value that has been read.
#[derive(Clone, Debug)]
pub(crate) enum V {
    Empty,
    Value(String),
    /// Where its bytes are.
    Bytes(String),
}

/// A value and its type.
#[derive(Clone, Debug)]
pub(crate) struct Val {
    pub(crate) c: C,
    pub(crate) v: V,
}

/// What an `Exit` may leave.
enum Scope {
    /// Where it ends, and whether anything leaves it.
    Block(String, Cell<bool>),
    /// Where it starts.
    Loop(String),
    /// The address and size of a variable.
    Storage(String, u64),
}

/// A parameter or a variable.
#[derive(Clone)]
struct Held {
    c: C,
    kind: Kind,
    at: String,
}

/// What a place is.
struct Spot {
    at: String,
    c: C,
    /// Whether it is aligned as its type asks.
    is_aligned: bool,
}

/// A witness.
enum Witness {
    Known(C),
    /// The address of its table, or of the size and alignment of a type.
    InTable(String),
}

/// What an atomic operation does to memory.
#[derive(Clone, Copy)]
enum Access {
    Load,
    Store,
    Update,
    Fence,
}

/// The order that LLVM gives an atomic operation. The feature `weak-atomics` takes it from all of them, for
/// tests that have to see what then goes wrong.
fn order(asked: Ordering, access: Access) -> &'static str {
    if cfg!(feature = "weak-atomics") {
        return "monotonic";
    }
    match (asked, access) {
        (Ordering::SeqCst, _) | (_, Access::Fence) => "seq_cst",
        (Ordering::AcquireRelease, Access::Load) => "acquire",
        (Ordering::AcquireRelease, Access::Store) => "release",
        (Ordering::AcquireRelease, Access::Update) => "acq_rel",
    }
}

/// The largest frame. No stack has room for a larger one, and to reserve a frame may always abort.
const MAX_FRAME: u64 = 1 << 30;

/// How many bytes of code may be written for one opened `dyn`, with all that are opened inside. A scope that opens one has its code
/// once for each type, and so has each scope that is inside. Twenty inside one another would else take all memory, and nobody would
/// learn why. LLVM couldn't do anything with a function of this size either.
const MAX_OPENING_CODE: usize = 1 << 26;

/// The most that LLVM lets an access say of its alignment.
const MAX_ACCESS_ALIGN: u64 = 1 << 32;

/// The largest element that LLVM can step over by its type, whose size it counts in bits.
const MAX_STEP: u64 = 1 << 60;

/// The runtime's system calls, which it defines by lines that start with `CALL(name`.
const RUNTIME: &str = include_str!("../../runtime/calls.c");

fn has_system_call(name: &str) -> bool {
    let defined = |line: &str| {
        let (own, _) = line.strip_prefix("CALL(")?.split_once([',', ')'])?;
        Some(own.trim() == name)
    };
    RUNTIME.lines().any(|line| defined(line) == Some(true))
}

/// The name of an operation, without what it is applied to.
pub(crate) fn head(operation: &impl std::fmt::Debug) -> String {
    let text = format!("{operation:?}");
    text.split(['(', ' '])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Tells of each statement of a body that assigns to a local, with what it assigns if that is an expression.
fn assignments(body: &Body, each: &mut impl FnMut(Local, Option<&Rvalue>)) {
    for statement in body {
        match statement {
            Statement::Assign(local, value) => each(*local, Some(value)),
            Statement::Vector(local, _)
            | Statement::Bulk(local, ..)
            | Statement::Call(local, ..)
            | Statement::ReadConstant(local, ..) => each(*local, None),
            Statement::WithStorage(local, _, body) => {
                each(*local, None);
                assignments(body, each);
            }
            Statement::WithWitness(.., body) | Statement::Block(body) | Statement::Loop(body) => {
                assignments(body, each);
            }
            Statement::Cond(_, on_true, on_false) => {
                assignments(on_true, each);
                assignments(on_false, each);
            }
            Statement::Switch(_, arms, otherwise) => {
                arms.iter().for_each(|arm| assignments(&arm.body, each));
                assignments(otherwise, each);
            }
            Statement::Store(..)
            | Statement::Exit(_)
            | Statement::Return(_)
            | Statement::Label(_)
            | Statement::Abort(_)
            | Statement::Unreachable => {}
        }
    }
}

/// The locals whose values the function returns as they are, also by way of other locals.
fn returned_locals(body: &Body) -> HashSet<Local> {
    let mut found = HashSet::new();
    returns(body, &mut found);
    let mut copies = Vec::new();
    assignments(body, &mut |local, value| {
        if let Some(Rvalue::Operand(Operand::Copy(from))) = value {
            copies.push((*from, local));
        }
    });
    loop {
        let before = found.len();
        for (from, to) in &copies {
            if found.contains(to) {
                found.insert(*from);
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// Finds the locals that a body returns.
fn returns(body: &Body, found: &mut HashSet<Local>) {
    for statement in body {
        match statement {
            Statement::Return(Operand::Copy(local)) => {
                found.insert(*local);
            }
            Statement::WithStorage(.., body)
            | Statement::WithWitness(.., body)
            | Statement::Block(body)
            | Statement::Loop(body) => returns(body, found),
            Statement::Cond(_, on_true, on_false) => {
                returns(on_true, found);
                returns(on_false, found);
            }
            Statement::Switch(_, arms, otherwise) => {
                arms.iter().for_each(|arm| returns(&arm.body, found));
                returns(otherwise, found);
            }
            _ => {}
        }
    }
}

/// Finds the labels that a coroutine can go on from, by their numbers. This is `from_label` in
/// `logic/semantics/denotation/src/Coroutine.antt`: of several with one number it is the first, and one in the body of
/// a `WithStorage` or a `WithWitness` isn't found.
fn find_labels<'a>(body: &'a Body, out: &mut BTreeMap<u32, &'a Statement>) {
    for statement in body {
        match statement {
            Statement::Label(number) => {
                out.entry(*number).or_insert(statement);
            }
            Statement::Block(body) | Statement::Loop(body) => find_labels(body, out),
            Statement::Cond(_, on_true, on_false) => {
                find_labels(on_true, out);
                find_labels(on_false, out);
            }
            Statement::Switch(_, arms, otherwise) => {
                arms.iter().for_each(|arm| find_labels(&arm.body, out));
                find_labels(otherwise, out);
            }
            _ => {}
        }
    }
}

/// A function that is being translated.
pub(crate) struct Fun<'u, 'a> {
    unit: &'u Unit<'a>,
    function: &'a Function,
    env: Env<'a>,
    parameters: Vec<(String, String)>,
    allocas: String,
    /// How many bytes those take at most.
    frame: u64,
    out: String,
    position: Position<'a>,
    count: usize,
    held: Vec<Held>,
    scopes: Vec<Scope>,
    /// Where a coroutine can go on from.
    labels: BTreeMap<u32, &'a Statement>,
    /// Those of them that are written.
    written_labels: HashSet<u32>,
    /// What statements that are still to come assign. The next of them is the last here.
    pub(crate) early: Vec<Early<'a>>,
    /// Nothing reaches what comes next.
    dead: bool,
    is_coroutine: bool,
    result: Pass,
    /// How LLVM writes the type of its result, with the attributes of that.
    result_type: String,
    /// Where a result of several parts is until the function ends, if a statement returns one.
    returned: Option<String>,
    name: &'a str,
    /// Whether it has generic arguments. Those may be what a table had.
    is_generic: bool,
    /// How many tables are open here, each as one of those that it may be.
    open_tables: usize,
    /// Where the code of the outermost of them starts.
    opened_at: usize,
    /// Where `out` has code that is only for one of several tables.
    arms: Vec<Range<usize>>,
    /// Why the program is refused, unless only such code leads to this function.
    doubts: Vec<String>,
    is_opener: bool,
    never_returns: bool,
    /// The locals that it returns as they are.
    given_back: HashSet<Local>,
}

/// The block that returns a result of several parts.
const RETURN: &str = "return";

impl<'u, 'a> Fun<'u, 'a> {
    /// Translates a function, for these generic arguments.
    pub(crate) fn translate(unit: &'u Unit<'a>, found: &'a Defined, args: &[C]) -> Definition {
        let borrowed = unit.types.borrowed(found, args);
        let sign = |fun: &mut Self, function| fun.signature(function, &borrowed);
        Self::define(unit, found, args, sign, Self::function)
    }

    /// Writes a function for one of the program's, with these generic arguments. The first step writes how its values
    /// are passed, and the second its code.
    fn define(
        unit: &'u Unit<'a>,
        found: &'a Defined,
        args: &[C],
        sign: impl FnOnce(&mut Self, &'a Function) -> Known<()>,
        write: impl FnOnce(&mut Self, &'a Function) -> Known<()>,
    ) -> Definition {
        unit.declare_abort();
        let function = found
            .function
            .as_ref()
            .expect("a program's functions have bodies");
        let (env, known) = match unit.types.env(&function.generics, args) {
            Ok(env) => (env, Ok(())),
            Err(lack) => (unit.types.env_of(&[]), Err(lack)),
        };
        let mut fun = Fun {
            unit,
            function,
            env,
            parameters: Vec::new(),
            allocas: String::new(),
            frame: 0,
            out: String::new(),
            position: Position::new(unit.types.program, found),
            count: 0,
            held: Vec::new(),
            scopes: Vec::new(),
            labels: BTreeMap::new(),
            written_labels: HashSet::new(),
            early: Vec::new(),
            dead: false,
            is_coroutine: !matches!(function.entry, Entry::Start),
            result: Pass::Empty,
            result_type: Pass::Empty.told_result_type(),
            returned: None,
            name: &found.name,
            is_generic: function.generics.parameter_count > 0,
            open_tables: 0,
            opened_at: 0,
            arms: Vec::new(),
            doubts: Vec::new(),
            is_opener: false,
            never_returns: false,
            given_back: returned_locals(&function.body),
        };
        let known = known
            .and_then(|()| sign(&mut fun, function))
            .inspect_err(|_| {
                // Its callers have no layout for these types either, so no call gets this far.
                fun.parameters.clear();
                fun.result = Pass::Empty;
                fun.result_type = Pass::Empty.told_result_type();
            });
        let why_none = match known.and_then(|()| write(&mut fun, function)) {
            Ok(()) => (fun.frame > MAX_FRAME).then_some(1),
            Err(lack) => {
                if !fun.never_gets_to(&lack) {
                    fun.note(&lack);
                }
                Some(3)
            }
        };
        if let Some(kind) = why_none {
            fun.allocas.clear();
            fun.out.clear();
            fun.arms.clear();
            fun.abort(kind);
        }
        let before = fun.allocas.len();
        let arms = fun.arms.into_iter();
        Definition {
            result: fun.result_type,
            parameters: fun.parameters,
            body: fun.allocas + &fun.out,
            arms: arms
                .map(|arm| arm.start + before..arm.end + before)
                .collect(),
            doubts: fun.doubts,
            is_opener: fun.is_opener,
            never_returns: fun.never_returns,
            origin: fun.position.into_origin(),
        }
    }

    /// How its values are passed, which every caller agrees on, and what is known of the memory that each parameter points to.
    fn signature(&mut self, function: &'a Function, borrowed: &[Option<Borrowed>]) -> Known<()> {
        let result = self.concrete(function.result)?;
        self.never_returns = !self.unit.types.layout(result)?.inhabited;
        self.result = self.unit.pass(result)?;
        self.result_type = self.result.told_result_type();
        if let Pass::Pointer = self.result {
            self.parameters.push(("ptr noalias".into(), "%ret".into()));
        }
        for (index, (ty, borrowed)) in function.parameters.iter().zip(borrowed).enumerate() {
            let name = format!("%a{index}");
            match self.unit.pass(self.concrete(*ty)?)? {
                Pass::Empty => {}
                Pass::Pointer => {
                    self.parameters
                        .push(("ptr noalias nocapture readonly".into(), name));
                }
                Pass::Leaves(leaves) => {
                    // A slice also has a length.
                    let is_address = |leaf: &Leaf| leaf.fact == Fact::NonNull;
                    let has_one = leaves.iter().filter(|leaf| is_address(leaf)).count() == 1;
                    let named = |(part, leaf): (usize, &Leaf)| {
                        let mut told = format!("{} {}", leaf.ty, leaf.fact.of_passed(&leaf.ty));
                        if let Some(borrowed) = borrowed
                            && has_one
                            && is_address(leaf)
                        {
                            told += &borrowed.words();
                        }
                        (told.trim_end().into(), format!("{name}.{part}"))
                    };
                    self.parameters.extend(leaves.iter().enumerate().map(named));
                }
                Pass::Words(count) => self.parameters.push((words_type(count), name)),
            }
        }
        Ok(())
    }

    fn function(&mut self, function: &'a Function) -> Known<()> {
        for index in 0..self.env.len() {
            self.unit.types.lookup(&self.env, index)?;
        }
        let count = function.parameters.len() + function.variables.len();
        let mut changed = HashSet::new();
        assignments(&function.body, &mut |local, value| {
            changed.insert(local);
            self.position.note(0..count, local, value);
        });
        for (index, ty) in function
            .parameters
            .iter()
            .chain(&function.variables)
            .enumerate()
        {
            let c = self.concrete(*ty)?;
            let (kind, layout) = (self.unit.kind(c)?, self.unit.types.layout(c)?);
            let is_parameter = index < function.parameters.len();
            let pass = if is_parameter {
                self.unit.pass(c)?
            } else {
                Pass::Empty
            };
            let is_borrowed = matches!(pass, Pass::Pointer) && !changed.contains(&(index as u32));
            let own = format!("%a{index}");
            let at = if is_borrowed {
                own.clone()
            } else {
                format!("%l{index}")
            };
            if !is_borrowed && kind != Kind::Empty {
                self.alloca(&at, layout.size, layout.align.max(8));
            }
            match &pass {
                Pass::Empty => {}
                Pass::Pointer => self.copy(&at, &own, layout.size),
                Pass::Leaves(leaves) => {
                    for (part, Leaf { at: by, ty, .. }) in leaves.iter().enumerate() {
                        let to = self.moved(&at, *by);
                        self.line(format_args!("store {ty} {own}.{part}, ptr {to}, align 1"));
                    }
                }
                Pass::Words(count) => self.store_words(&at, &own, *count, layout.size),
            }
            self.held.push(Held { c, kind, at });
        }
        let mut resume = None;
        if let Entry::Resume(place, local, count) = &function.entry {
            let from = self.place(place)?.at;
            let tag = self.ins(format_args!("load i32, ptr {from}, align 4"));
            self.set_scalar(*local, U32, tag.clone())?;
            let choice = self.new_label();
            self.jump(&choice);
            find_labels(&function.body, &mut self.labels);
            resume = Some((choice, tag, *count));
        }
        self.body(&function.body);
        if !self.dead {
            self.unreachable();
        }
        if let Some(home) = self.returned.take() {
            self.return_result(&home);
        }
        // This comes last, since only the body tells which of the labels are written.
        if let Some((choice, tag, count)) = resume {
            let (lost, mut list) = (self.new_label(), String::new());
            for number in self.labels.keys().filter(|number| **number < count) {
                if !self.written_labels.contains(number) {
                    return refused(format!(
                        "it can be resumed at the label {number}, but nothing could be made of the code there"
                    ));
                }
                write!(list, " i32 {number}, label %resume{number}")
                    .expect("a string takes any text");
            }
            self.begin(&choice);
            self.line(format_args!("switch i32 {tag}, label %{lost} [{list} ]"));
            self.begin(&lost);
            self.abort(0);
        }
        Ok(())
    }

    // ---- Writing instructions

    /// Writes an instruction with no result. All go through here, but for those that reserve memory, which the machine code
    /// has no place for.
    pub(crate) fn line(&mut self, instruction: impl Display) {
        self.position.write(&mut self.out, instruction);
    }

    /// Writes an instruction, and gives its result.
    pub(crate) fn ins(&mut self, instruction: impl Display) -> String {
        self.count += 1;
        let result = format!("%t{}", self.count);
        self.line(format_args!("{result} = {instruction}"));
        result
    }

    /// Reserves memory for as long as the function runs.
    fn alloca(&mut self, name: &str, size: u64, align: u64) {
        self.frame = self.frame.saturating_add(size).saturating_add(align);
        writeln!(
            self.allocas,
            "  {name} = alloca [{size} x i8], align {align}"
        )
        .expect("a string takes any text");
    }

    pub(crate) fn scratch(&mut self, size: u64, align: u64) -> String {
        self.count += 1;
        let name = format!("%s{}", self.count);
        self.alloca(&name, size, align);
        name
    }

    /// Calls an intrinsic or a function of the runtime, and gives its result. Each argument is a type and a
    /// value.
    pub(crate) fn intrinsic(
        &mut self,
        name: &str,
        result: &str,
        arguments: &[(&str, &str)],
    ) -> String {
        let call = self.outside_call(name, result, arguments);
        self.ins(call)
    }

    /// The same, for one with no result.
    fn perform(&mut self, name: &str, arguments: &[(&str, &str)]) {
        let call = self.outside_call(name, "void", arguments);
        self.line(call);
    }

    fn outside_call(&self, name: &str, result: &str, arguments: &[(&str, &str)]) -> String {
        let types: Vec<&str> = arguments.iter().map(|it| it.0).collect();
        let list: Vec<String> = arguments
            .iter()
            .map(|it| format!("{} {}", it.0, it.1))
            .collect();
        self.unit.declare(
            format!("@{name}"),
            format!("declare {result} @{name}({})", types.join(", ")),
        );
        format!("call {result} @{name}({})", list.join(", "))
    }

    /// Refuses the program, since it has something that isn't translated.
    fn unsupported<R>(&self, what: impl Display) -> Known<R> {
        refused(format!("{what} isn't supported"))
    }

    /// Refuses the program, since the official semantics gives something in it no meaning whatever the values
    /// are. The official type checker refuses it too.
    pub(crate) fn meaningless<R>(&self, what: impl Display) -> Known<R> {
        refused(format!("{what} has no meaning"))
    }

    fn note(&self, lack: &Lack) {
        if let Lack::Misfit(why) | Lack::OtherType(why) | Lack::Refused(why) = lack {
            self.unit.refuse(self.name, why);
        }
    }

    /// Whether the program can't get to code for which something is missing, unless it is undefined anyway. Different `dyn`s
    /// can have one trait for their tables, and then a scope that opens such a table is also written for witnesses that
    /// only the tables of another `dyn` have. Those may lack what the scope uses, and so may a generic function that the
    /// scope gives one of them to. Whether other code calls that function too is only known in the end.
    fn never_gets_to(&mut self, lack: &Lack) -> bool {
        match lack {
            Lack::Misfit(_) => self.is_generic || self.open_tables > 0,
            Lack::OtherType(why) => {
                if self.is_generic && self.open_tables == 0 {
                    self.doubts.push(format!("in `{}`: {why}", self.name));
                }
                self.is_generic || self.open_tables > 0
            }
            Lack::TypeOverflow | Lack::Refused(_) => false,
        }
    }

    /// Ends what has no value. After what refuses the program, the rest is still looked at, for all that is
    /// wrong with it to be reported at once.
    fn stop(&mut self, lack: Lack) {
        if self.never_gets_to(&lack) {
            return self.unreachable();
        }
        self.note(&lack);
        if lack == Lack::TypeOverflow {
            self.abort(3);
        }
    }

    fn new_label(&mut self) -> String {
        self.count += 1;
        format!("b{}", self.count)
    }

    fn begin(&mut self, label: &str) {
        writeln!(self.out, "{label}:").expect("a string takes any text");
        self.dead = false;
    }

    fn jump(&mut self, label: &str) {
        if !self.dead {
            self.line(format_args!("br label %{label}"));
        }
        self.dead = true;
    }

    fn unreachable(&mut self) {
        self.line("unreachable");
        self.dead = true;
    }

    fn abort(&mut self, kind: u32) {
        self.line(format_args!("call void @rattle_abort(i32 {kind})"));
        self.unreachable();
    }

    /// Aborts if this test is true.
    fn abort_if(&mut self, test: &str, kind: u32) {
        let (fails, goes_on) = (self.new_label(), self.new_label());
        self.line(format_args!(
            "br i1 {test}, label %{fails}, label %{goes_on}"
        ));
        self.begin(&fails);
        self.abort(kind);
        self.begin(&goes_on);
    }

    // ---- Memory

    fn moved(&mut self, at: &str, by: u64) -> String {
        if by == 0 {
            return at.into();
        }
        self.ins(format_args!("getelementptr i8, ptr {at}, i64 {by}"))
    }

    /// The address of an element of this size, by its number.
    fn stepped(&mut self, at: &str, step: u64, index: &str) -> String {
        if step == 1 {
            return self.ins(format_args!("getelementptr i8, ptr {at}, i64 {index}"));
        }
        if step <= MAX_STEP {
            return self.ins(format_args!(
                "getelementptr [{step} x i8], ptr {at}, i64 {index}"
            ));
        }
        let by = self.ins(format_args!("mul i64 {index}, {step}"));
        self.ins(format_args!("getelementptr i8, ptr {at}, i64 {by}"))
    }

    /// Copies bytes that don't overlap.
    fn copy(&mut self, to: &str, from: &str, size: u64) {
        if size > 0 && to != from {
            self.transfer("memcpy", to, from, &size.to_string());
        }
    }

    fn transfer(&mut self, how: &str, to: &str, from: &str, size: &str) {
        let arguments = [("ptr", to), ("ptr", from), ("i64", size), ("i1", "false")];
        self.perform(&format!("llvm.{how}.p0.p0.i64"), &arguments);
    }

    fn fill(&mut self, to: &str, byte: &str, size: &str) {
        let arguments = [("ptr", to), ("i8", byte), ("i64", size), ("i1", "false")];
        self.perform("llvm.memset.p0.i64", &arguments);
    }

    fn begin_or_end(&mut self, which: &str, at: &str, size: u64) {
        // A coroutine may leave the middle of a variable's life, and come back to it.
        if !self.is_coroutine {
            let size = size.to_string();
            self.perform(
                &format!("llvm.lifetime.{which}.p0"),
                &[("i64", &size), ("ptr", at)],
            );
        }
    }

    // ---- Values

    fn concrete(&self, ty: Ty) -> Known<C> {
        self.unit.types.resolve(&self.env, ty)
    }

    fn size(&self, c: C) -> Known<u64> {
        Ok(self.unit.types.layout(c)?.size)
    }

    /// Fails unless a scalar of this type can be held as another type.
    fn check_scalar(&self, wanted: C, given: Ty) -> Known<()> {
        let types = &self.unit.types;
        types.check_alike(wanted, types.scalar(given))
    }

    fn held(&self, local: Local) -> Known<Held> {
        match self.held.get(local as usize) {
            Some(held) => Ok(held.clone()),
            None => refused(format!("it has no local {local}")),
        }
    }

    /// Reads an operand.
    pub(crate) fn read(&mut self, operand: &Operand) -> Known<Val> {
        let (ty, bits) = match operand {
            Operand::Copy(local) => {
                let Held { c, kind, at } = self.held(*local)?;
                let v = match kind {
                    Kind::Empty => V::Empty,
                    Kind::Value(t) => {
                        V::Value(self.ins(format_args!("load {}, ptr {at}, align 1", t.ll())))
                    }
                    Kind::Bytes => V::Bytes(at),
                };
                return Ok(Val { c, v });
            }
            Operand::Constant(ty, bits) => (*ty, u128::from(*bits)),
            Operand::WideConstant(ty, bits) => (*ty, *bits),
        };
        let c = self.concrete(ty)?;
        self.unit.types.check_constant(c, bits)?;
        let v = match self.unit.kind(c)? {
            Kind::Empty => V::Empty,
            Kind::Value(t) => V::Value(constant(t.s, bits)),
            // It is a `MaybeUninit`, whose constants are uninitialized.
            Kind::Bytes => {
                let layout = self.unit.types.layout(c)?;
                V::Bytes(self.scratch(layout.size, layout.align))
            }
        };
        Ok(Val { c, v })
    }

    /// An SSA value, for a scalar or a vector.
    pub(crate) fn value(&mut self, operand: &Operand) -> Known<(String, T)> {
        let val = self.read(operand)?;
        match (val.v, self.unit.kind(val.c)?) {
            (V::Value(s), Kind::Value(t)) => Ok((s, t)),
            _ => {
                let name = self.unit.types.name(val.c);
                refused(format!(
                    "a value of the type `{name}` is given for a number, a pointer or a vector"
                ))
            }
        }
    }

    /// The SSA value of one of an operation's operands.
    fn argument(&mut self, operands: &[Operand], index: usize) -> Known<(String, T)> {
        self.value(operand_at(operands, index)?)
    }

    /// Reads a value of this type from memory.
    fn load(&mut self, at: &str, c: C, align: u64) -> Known<Val> {
        let fact = self.fact_of(c)?;
        self.load_known(at, c, align, fact)
    }

    /// What is known of all values of a type that are held as scalars or vectors.
    fn fact_of(&self, c: C) -> Known<Fact> {
        Ok(match self.unit.kind(c)? {
            Kind::Value(t) => Fact::of(t),
            Kind::Empty | Kind::Bytes => Fact::Nothing,
        })
    }

    /// Reads a value of this type of which this is known.
    fn load_known(&mut self, at: &str, c: C, align: u64, fact: Fact) -> Known<Val> {
        let v = match self.unit.kind(c)? {
            Kind::Empty => V::Empty,
            Kind::Value(t) => {
                let ty = t.ll();
                let told = fact.of_load(&ty);
                V::Value(self.ins(format_args!("load {ty}, ptr {at}, align {align}{told}")))
            }
            Kind::Bytes => V::Bytes(at.into()),
        };
        Ok(Val { c, v })
    }

    fn store(&mut self, at: &str, val: &Val, align: u64) -> Known<()> {
        match (&val.v, self.unit.kind(val.c)?) {
            (V::Value(s), Kind::Value(t)) => {
                self.line(format_args!(
                    "store {} {s}, ptr {at}, align {align}",
                    t.ll()
                ));
            }
            (V::Bytes(from), _) => {
                let size = self.size(val.c)?;
                self.copy(at, from, size);
            }
            _ => {}
        }
        Ok(())
    }

    fn set(&mut self, local: Local, val: Val) -> Known<()> {
        let Held { c, at, .. } = self.held(local)?;
        self.unit.types.check_alike(c, val.c)?;
        if let V::Bytes(from) = &val.v {
            if *from != at {
                // A part of a local may move to its start.
                let size = self.size(val.c)?;
                self.transfer("memmove", &at, from, &size.to_string());
            }
            return Ok(());
        }
        self.store(&at, &val, 1)
    }

    fn set_value(&mut self, local: Local, s: String) -> Known<()> {
        let c = self.held(local)?.c;
        self.set(local, Val { c, v: V::Value(s) })
    }

    /// Assigns a scalar of this type.
    pub(crate) fn set_scalar(&mut self, local: Local, ty: Ty, s: String) -> Known<()> {
        let c = self.unit.types.scalar(ty);
        self.set(local, Val { c, v: V::Value(s) })
    }

    /// In memory, for a field or another type to be read from.
    fn in_memory(&mut self, val: &Val) -> Known<String> {
        if let V::Bytes(at) = &val.v {
            return Ok(at.clone());
        }
        let layout = self.unit.types.layout(val.c)?;
        let at = self.scratch(layout.size.max(1), layout.align);
        self.store(&at, val, 1)?;
        Ok(at)
    }

    /// The same value, of which LLVM then knows nothing. This is how rustc does it: assembly with no instructions gets
    /// the address of a copy, and may have changed that and all other memory that it can reach.
    fn hide(&mut self, val: &Val) -> Known<Val> {
        let (layout, c) = (self.unit.types.layout(val.c)?, val.c);
        if let V::Empty = val.v {
            self.line("call void asm sideeffect \"\", \"~{memory}\"()");
            return Ok(Val { c, v: V::Empty });
        }
        let at = self.scratch(layout.size, layout.align);
        self.store(&at, val, 1)?;
        self.line(format_args!(
            "call void asm sideeffect \"\", \"r,~{{memory}}\"(ptr {at})"
        ));
        self.load(&at, c, 1)
    }

    // ---- Places

    fn place(&mut self, place: &Place) -> Known<Spot> {
        let (mut at, _) = self.value(&place.pointer)?;
        let (mut c, mut by, mut is_aligned) = (self.concrete(place.ty)?, 0u64, true);
        for projection in &place.projections {
            let (index, step) = match projection {
                Projection::Unaligned => {
                    is_aligned = false;
                    continue;
                }
                Projection::Field(variant, index) => {
                    let (offset, ty) = self
                        .unit
                        .types
                        .layout(c)?
                        .field(*variant, u64::from(*index))?;
                    by = by.wrapping_add(offset);
                    c = ty;
                    continue;
                }
                Projection::Element(index) => {
                    let (element, step) = self.element_of(c)?;
                    c = element;
                    (index, step)
                }
                Projection::Further(index) => (index, self.size(c)?),
            };
            if let Operand::Constant(_, n) = index {
                by = by.wrapping_add(n.wrapping_mul(step));
                continue;
            }
            let (index, _) = self.value(index)?;
            let base = self.moved(&at, by);
            by = 0;
            at = self.stepped(&base, step, &index);
        }
        Ok(Spot {
            at: self.moved(&at, by),
            c,
            is_aligned,
        })
    }

    /// The type and size of an array's or a vector's elements.
    fn element_of(&self, c: C) -> Known<(C, u64)> {
        match self.unit.types.layout(c)?.parts {
            Parts::Elements(element, size, _) => Ok((element, size)),
            _ => refused(format!("`{}` has no elements", self.unit.types.name(c))),
        }
    }

    fn align_at(&self, spot: &Spot) -> Known<u64> {
        let align = self.unit.types.layout(spot.c)?.align;
        Ok(if spot.is_aligned {
            align.min(MAX_ACCESS_ALIGN)
        } else {
            1
        })
    }

    /// The number of the variant whose tag is at this address, as an `i32`.
    fn variant(&mut self, layout: &Layout, at: &str, is_aligned: bool) -> String {
        let (by, size) = layout.tag;
        let tagged = layout
            .tags
            .iter()
            .enumerate()
            .filter_map(|(n, tag)| tag.map(|tag| (n as u64, tag)));
        let known: Vec<(u64, u64)> = tagged.collect();
        let (Some((first, first_tag)), Some((last, _))) =
            (known.first().copied(), known.last().copied())
        else {
            return layout.untagged.unwrap_or(0).to_string();
        };
        let from = self.moved(at, by);
        let align = if is_aligned {
            size.min(layout.align)
        } else {
            1
        };
        let bits = size * 8;
        // Any other number stands for the variant without a tag, if there is one.
        let told = match layout.untagged {
            Some(_) => Fact::Defined,
            None => Fact::one_of(known.iter().map(|(_, tag)| *tag)),
        };
        let told = told.of_load(&format!("i{bits}"));
        let tag = self.ins(format_args!(
            "load i{bits}, ptr {from}, align {align}{told}"
        ));
        let mask = u64::MAX >> (64 - bits);
        // Whether the tags go up as the numbers do, from the first of each.
        let is_run = known
            .iter()
            .all(|(n, tag)| tag.wrapping_sub(first_tag) & mask == n - first);
        if is_run {
            let mut minus = |from: &str, by: u64| {
                if by == 0 {
                    from.to_string()
                } else {
                    self.ins(format_args!("sub i{bits} {from}, {by}"))
                }
            };
            // A number may need more bits than its tag has. Then only its distance from the first fits those.
            let base = if last <= mask { 0 } else { first };
            let moved = minus(&tag, first_tag.wrapping_sub(first - base) & mask);
            let from_first = if layout.untagged.is_some() {
                minus(&moved, first - base)
            } else {
                String::new()
            };
            let mut narrow = match bits {
                32 => moved,
                64 => self.ins(format_args!("trunc i64 {moved} to i32")),
                _ => self.ins(format_args!("zext i{bits} {moved} to i32")),
            };
            if base != 0 {
                narrow = self.ins(format_args!("add i32 {narrow}, {base}"));
            }
            let Some(host) = layout.untagged else {
                return narrow;
            };
            let is_guest = self.ins(format_args!(
                "icmp ule i{bits} {from_first}, {}",
                last - first
            ));
            return self.ins(format_args!(
                "select i1 {is_guest}, i32 {narrow}, i32 {host}"
            ));
        }
        let mut found = layout
            .untagged
            .map_or(first.to_string(), |host| host.to_string());
        for (n, own) in known {
            let is_same = self.ins(format_args!("icmp eq i{bits} {tag}, {own}"));
            found = self.ins(format_args!("select i1 {is_same}, i32 {n}, i32 {found}"));
        }
        found
    }

    /// Tells LLVM that the variant without a tag is here, which was just made. What is in the place of the tag is then none of
    /// the numbers that a valid value never has there.
    fn assume_no_tag(&mut self, layout: &Layout, at: &str) {
        let tags = layout.tags.iter().flatten().copied();
        let (Some(first), Some(last)) = (tags.clone().min(), tags.clone().max()) else {
            return;
        };
        let ty = format!("i{}", layout.tag.1 * 8);
        let from = self.moved(at, layout.tag.0);
        let has_none = if (first, last) == (0, 0) && layout.tag.1 == 8 {
            // As a pointer, which it may be
            let found = self.ins(format_args!("load ptr, ptr {from}, align 1"));
            self.ins(format_args!("icmp ne ptr {found}, null"))
        } else {
            let found = self.ins(format_args!("load {ty}, ptr {from}, align 1"));
            if first == last {
                self.ins(format_args!("icmp ne {ty} {found}, {first}"))
            } else if last - first == tags.count() as u64 - 1 {
                let by = self.ins(format_args!("sub {ty} {found}, {first}"));
                self.ins(format_args!("icmp ugt {ty} {by}, {}", last - first))
            } else {
                return;
            }
        };
        self.perform("llvm.assume", &[("i1", &has_none)]);
    }

    // ---- Witnesses

    fn witness(&mut self, source: &GenericArg) -> Known<Witness> {
        Ok(match source {
            GenericArg::Known(index) => Witness::Known(self.unit.types.lookup(&self.env, *index)?),
            GenericArg::FromTable(table) => Witness::InTable(self.value(table)?.0),
            GenericArg::TablePart(table, index) => {
                let table = self.value(table)?.0;
                self.unit.tables.note(Use::Part(*index));
                let part = self.entry_below(&table, word_of_part(*index), "ptr");
                // A table has none for a part that nests too deeply or is too large.
                let is_missing = self.ins(format_args!("icmp eq ptr {part}, null"));
                self.abort_if(&is_missing, 3);
                Witness::InTable(part)
            }
        })
    }

    /// Reads a word of a table from below its address. The first there is 1.
    fn entry_below(&mut self, table: &str, word: u64, ty: &str) -> String {
        let by = word * 8;
        let at = self.ins(format_args!("getelementptr i8, ptr {table}, i64 -{by}"));
        self.ins(format_args!(
            "load {ty}, ptr {at}, align 8, !invariant.load !{{}}"
        ))
    }

    fn table_address(&self, witness: Witness) -> Known<String> {
        match witness {
            Witness::Known(c) => self.unit.table(c),
            Witness::InTable(at) => Ok(at),
        }
    }

    fn arguments(&self, args: &[GenericArg]) -> Known<Vec<C>> {
        let known = |arg: &GenericArg| match arg {
            GenericArg::Known(index) => self.unit.types.lookup(&self.env, *index),
            _ => refused("a function gets a type that is only known when the program runs"),
        };
        args.iter().map(known).collect()
    }

    /// The address of the function that is named here.
    fn callee(&mut self, named: &FunctionRef) -> Known<String> {
        match named {
            FunctionRef::Function(id, args) => {
                let args = self.arguments(args)?;
                Ok(self.unit.function(*id, args)?.to_string())
            }
            FunctionRef::Method(source, trait_id, index, more) => {
                let (witness, more) = (self.witness(source)?, self.arguments(more)?);
                let table = match witness {
                    Witness::Known(witness) => {
                        return self.method(witness, *trait_id, *index, &more);
                    }
                    Witness::InTable(table) => table,
                };
                if more.is_empty() {
                    self.unit.tables.note(Use::Method(*trait_id, *index));
                    let entry = self.moved(&table, u64::from(*index) * 8);
                    return Ok(self.ins(format_args!(
                        "load ptr, ptr {entry}, align 8, !invariant.load !{{}}"
                    )));
                }
                let home = self.scratch(8, 8);
                self.among_tables(&table, *trait_id, |me, witness| {
                    let method = me.method(witness, *trait_id, *index, &more)?;
                    me.line(format_args!("store ptr {method}, ptr {home}, align 8"));
                    Ok(())
                });
                if self.dead {
                    // No table of the program has the method, so nothing gets here. What uses it still needs
                    // a block to be in.
                    let label = self.new_label();
                    self.begin(&label);
                }
                Ok(self.ins(format_args!("load ptr, ptr {home}, align 8")))
            }
            FunctionRef::Indirect(pointer) => Ok(self.value(pointer)?.0),
            FunctionRef::IndirectC(_) => {
                self.meaningless("a pointer of C's in place of one of the program's own")
            }
        }
    }

    fn method(&self, witness: C, trait_id: ItemId, index: u32, more: &[C]) -> Known<String> {
        let (id, args) = self.unit.types.method(witness, trait_id, index, more)?;
        Ok(self.unit.function(id, args)?.to_string())
    }

    /// Does something for whichever of a trait's tables this is. The whole program is known, so it is one of
    /// them, and its number says which.
    fn among_tables(
        &mut self,
        table: &str,
        trait_id: ItemId,
        mut each: impl FnMut(&mut Self, C) -> Known<()>,
    ) {
        self.is_opener = true;
        self.unit.tables.note(Use::Number(trait_id));
        let witnesses = self.unit.tables_of(trait_id);
        let parts = self.unit.types.program.part_counts.get(&trait_id);
        let (Some(parts), false) = (parts, witnesses.is_empty()) else {
            return self.unreachable();
        };
        let number = self.entry_below(table, word_of_number(*parts), "i64");
        let (none, end) = (self.new_label(), self.new_label());
        let labels: Vec<String> = witnesses.iter().map(|_| self.new_label()).collect();
        let list: String = labels
            .iter()
            .enumerate()
            .map(|(n, label)| format!(" i64 {n}, label %{label}"))
            .collect();
        self.line(format_args!("switch i64 {number}, label %{none} [{list} ]"));
        let (mut goes_on, from) = (false, self.out.len());
        if self.open_tables == 0 {
            self.opened_at = from;
        }
        for (label, witness) in labels.iter().zip(witnesses) {
            self.begin(label);
            self.open_tables += 1;
            let is_inside = self.open_tables > 1;
            let done = if is_inside && self.out.len() - self.opened_at > MAX_OPENING_CODE {
                refused(
                    "it has too many `dyn`s open at once, since its code has a copy for each combination of their types. A block around each use of one ends that sooner",
                )
            } else {
                each(self, witness)
            };
            if let Err(lack) = done {
                self.stop(lack);
            }
            self.open_tables -= 1;
            goes_on |= !self.dead;
            self.jump(&end);
        }
        if self.open_tables == 0 {
            self.arms.push(from..self.out.len());
        }
        self.begin(&none);
        self.unreachable();
        if goes_on {
            self.begin(&end);
        }
    }

    // ---- Calls

    fn call(&mut self, target: Local, named: &FunctionRef, operands: &[Operand]) -> Known<()> {
        if self.call_c(target, named, operands)? {
            return Ok(());
        }
        let callee = self.callee(named)?;
        let Held {
            c: result,
            at: home,
            ..
        } = self.held(target)?;
        let signature = self.unit.signature_of(&callee);
        if let Some(signature) = &signature {
            if signature.parameters.len() != operands.len() {
                return refused(format!(
                    "a function that takes {} values is given {}",
                    signature.parameters.len(),
                    operands.len()
                ));
            }
            self.unit.types.check_alike(result, signature.result)?;
        }
        let (pass, layout) = (self.unit.pass(result)?, self.unit.types.layout(result)?);
        let (ty, told) = (pass.result_type(), pass.told_result_type());
        let (mut arguments, mut returned) = (Vec::new(), home.clone());
        if let Pass::Pointer = pass {
            if operands.contains(&Operand::Copy(target)) {
                returned = self.scratch(layout.size, layout.align);
            }
            arguments.push(("ptr noalias".to_string(), returned.clone()));
        }
        for (index, operand) in operands.iter().enumerate() {
            let val = self.read(operand)?;
            if let Some(signature) = &signature {
                self.unit
                    .types
                    .check_alike(signature.parameters[index], val.c)?;
            }
            match self.unit.pass(val.c)? {
                Pass::Empty => {}
                Pass::Pointer => {
                    let at = self.in_memory(&val)?;
                    arguments.push(("ptr noalias nocapture readonly".into(), at));
                }
                Pass::Leaves(leaves) => match &val.v {
                    V::Value(s) => arguments.push((leaves[0].ty.clone(), s.clone())),
                    V::Bytes(at) => {
                        for leaf in leaves.iter() {
                            let part = self.load_leaf(at, leaf);
                            arguments.push((leaf.ty.clone(), part));
                        }
                    }
                    V::Empty => {}
                },
                Pass::Words(count) => {
                    let words = self.words_of(&val, count)?;
                    arguments.push((words_type(count), words));
                }
            }
        }
        let list: Vec<String> = arguments
            .iter()
            .map(|it| format!("{} {}", it.0, it.1))
            .collect();
        // What is still to be computed of a value needs the frame. But LLVM can keep the sum of such values in a loop in place of the
        // calls, and then an endless recursion never runs out of stack. The official compiler has no such loops, though a call whose
        // value is returned as it is may take the place of its caller there too (`compiler/backend/codegen/optimizing`).
        let is_combined =
            matches!(pass, Pass::Leaves(_) | Pass::Words(_)) && !self.given_back.contains(&target);
        let kind = if is_combined { "notail call" } else { "call" };
        let call = format!("{kind} {told} {callee}({})", list.join(", "));
        match &pass {
            Pass::Empty | Pass::Pointer => self.line(call),
            Pass::Words(count) => {
                let words = self.ins(call);
                self.store_words(&home, &words, *count, layout.size);
            }
            Pass::Leaves(leaves) => {
                let all = self.ins(call);
                for (index, leaf) in leaves.iter().enumerate() {
                    let part = if leaves.len() == 1 {
                        all.clone()
                    } else {
                        self.ins(format_args!("extractvalue {ty} {all}, {index}"))
                    };
                    let to = self.moved(&home, leaf.at);
                    self.line(format_args!("store {} {part}, ptr {to}, align 1", leaf.ty));
                }
            }
        }
        if returned != home {
            self.copy(&home, &returned, layout.size);
        }
        if !layout.inhabited {
            self.unreachable();
        }
        Ok(())
    }

    /// Reads one of the scalars that hold the value at this address.
    fn load_leaf(&mut self, at: &str, leaf: &Leaf) -> String {
        let from = self.moved(at, leaf.at);
        self.ins(format_args!("load {}, ptr {from}, align 1", leaf.ty))
    }

    /// A value's bytes as one or two words.
    fn words_of(&mut self, val: &Val, count: u64) -> Known<String> {
        let at = self.in_memory(val)?;
        let words = self.scratch(count * 8, 8);
        let size = self.size(val.c)?;
        self.copy(&words, &at, size);
        Ok(self.ins(format_args!(
            "load {}, ptr {words}, align 8",
            words_type(count)
        )))
    }

    /// Stores a value whose bytes are in one or two words.
    fn store_words(&mut self, to: &str, words: &str, count: u64, size: u64) {
        let at = self.scratch(count * 8, 8);
        self.line(format_args!(
            "store {} {words}, ptr {at}, align 8",
            words_type(count)
        ));
        self.copy(to, &at, size);
    }

    fn finish(&mut self, operand: &Operand) -> Known<()> {
        let val = self.read(operand)?;
        let result = self.concrete(self.function.result)?;
        self.unit.types.check_alike(result, val.c)?;
        let pass = self.result.clone();
        match (&pass, &val.v) {
            (Pass::Empty, _) => self.line("ret void"),
            (Pass::Pointer, _) => {
                self.store("%ret", &val, 1)?;
                self.line("ret void");
            }
            (Pass::Leaves(leaves), V::Value(s)) => {
                self.line(format_args!("ret {} {s}", leaves[0].ty))
            }
            (Pass::Leaves(leaves), V::Bytes(at)) if leaves.len() == 1 => {
                let only = self.load_leaf(at, &leaves[0]);
                self.line(format_args!("ret {} {only}", leaves[0].ty));
            }
            (Pass::Leaves(_), V::Empty) => unreachable!("a value with leaves isn't empty"),
            (Pass::Words(1), _) => {
                let word = self.words_of(&val, 1)?;
                self.line(format_args!("ret {} {word}", words_type(1)));
            }
            (Pass::Leaves(_) | Pass::Words(_), _) => {
                self.keep_result(&pass, &val)?;
                self.jump(RETURN);
            }
        }
        self.dead = true;
        Ok(())
    }

    /// Puts a result of several parts where the function's only `ret` of one takes it from.
    ///
    /// With a `ret` for each statement, LLVM would make one of them itself, and choose there between the results as a
    /// whole. Then it couldn't tell what is known of a part. In a caller that has this function inlined, a branch on whether an
    /// `Option` has something would come again after the branch in here that had decided it.
    fn keep_result(&mut self, pass: &Pass, val: &Val) -> Known<()> {
        let layout = self.unit.types.layout(val.c)?;
        let home = match &self.returned {
            Some(home) => home.clone(),
            None => {
                let home = self.scratch(layout.size.next_multiple_of(8), layout.align.max(8));
                self.returned.insert(home).clone()
            }
        };
        let from = self.in_memory(val)?;
        let Pass::Leaves(leaves) = pass else {
            self.copy(&home, &from, layout.size);
            return Ok(());
        };
        for leaf in leaves.iter() {
            let part = self.load_leaf(&from, leaf);
            let to = self.moved(&home, leaf.at);
            self.line(format_args!("store {} {part}, ptr {to}, align 1", leaf.ty));
        }
        Ok(())
    }

    /// Ends the function with the result that is kept there.
    fn return_result(&mut self, home: &str) {
        let pass = self.result.clone();
        let ty = pass.result_type();
        self.begin(RETURN);
        let mut all = String::from("poison");
        match &pass {
            Pass::Leaves(leaves) => {
                for (index, leaf) in leaves.iter().enumerate() {
                    let part = self.load_leaf(home, leaf);
                    all = self.ins(format_args!(
                        "insertvalue {ty} {all}, {} {part}, {index}",
                        leaf.ty
                    ));
                }
            }
            _ => all = self.ins(format_args!("load {ty}, ptr {home}, align 8")),
        }
        self.line(format_args!("ret {ty} {all}"));
        self.dead = true;
    }

    // ---- Statements

    fn body(&mut self, body: &'a Body) {
        for (index, statement) in body.iter().enumerate() {
            if self.dead {
                // A coroutine may come back to a label in here.
                if !self.is_coroutine {
                    return;
                }
                let label = self.new_label();
                self.begin(&label);
            }
            let before = self.position.enter(body, index);
            let done = match self.assign_folded(body, index) {
                Ok(false) => self.statement(statement),
                other => other.map(|_| ()),
            };
            if let Err(lack) = done {
                self.stop(lack);
            }
            self.position.leave(before);
        }
    }

    fn statement(&mut self, statement: &'a Statement) -> Known<()> {
        match statement {
            Statement::Assign(target, rvalue) => {
                let val = self.rvalue(*target, rvalue)?;
                self.set(*target, val)?;
            }
            Statement::Store(place, source) => {
                let spot = self.place(place)?;
                let align = self.align_at(&spot)?;
                let val = self.read(source)?;
                self.unit.types.check_alike(spot.c, val.c)?;
                self.store(&spot.at, &val, align)?;
            }
            Statement::Vector(target, op) => self.vector(*target, op)?,
            Statement::Bulk(target, op, sources) => self.bulk(*target, *op, sources)?,
            Statement::Call(target, named, operands) => self.call(*target, named, operands)?,
            Statement::ReadConstant(target, source, trait_id, index) => {
                let c = self.held(*target)?.c;
                let at = match self.witness(source)? {
                    Witness::Known(witness) => {
                        match self.unit.constant_of(witness, *trait_id, *index)? {
                            ConstantAt::Static(id) => self.unit.static_pointer(id)?,
                            ConstantAt::Number(n) => {
                                self.check_scalar(c, U64)?;
                                return self.set_value(*target, n.to_string());
                            }
                        }
                    }
                    Witness::InTable(table) => {
                        let counts = &self.unit.types.program.part_counts;
                        let Some(parts) = counts.get(trait_id) else {
                            // No type has the trait, so there is no such table.
                            self.unreachable();
                            return Ok(());
                        };
                        self.unit.tables.note(Use::Constant(*trait_id, *index));
                        self.entry_below(&table, word_of_constant(*parts, *index), "ptr")
                    }
                };
                let align = self.unit.types.layout(c)?.align.min(MAX_ACCESS_ALIGN);
                let val = self.load(&at, c, align)?;
                self.set(*target, val)?;
            }
            Statement::WithStorage(target, ty, body) => {
                let layout = self.unit.types.layout(self.concrete(*ty)?)?;
                let size = layout.size.max(1);
                let at = self.scratch(size, layout.align);
                self.begin_or_end("start", &at, size);
                self.set_value(*target, at.clone())?;
                self.scopes.push(Scope::Storage(at.clone(), size));
                self.body(body);
                self.scopes.pop();
                if !self.dead {
                    self.begin_or_end("end", &at, size);
                }
            }
            Statement::WithWitness(table, trait_id, terms, variables, body) => {
                let (table, _) = self.value(table)?;
                let (outer, outer_count) = (self.env.clone(), self.held.len());
                self.among_tables(&table, *trait_id, |me, witness| {
                    let opened = me.open(witness, terms, variables);
                    if opened.is_ok() {
                        let own = outer_count..me.held.len();
                        assignments(body, &mut |local, value| {
                            me.position.note(own.clone(), local, value);
                        });
                        me.body(body);
                    }
                    me.env = outer.clone();
                    me.held.truncate(outer_count);
                    me.position.forget_from(outer_count);
                    opened
                });
            }
            Statement::Cond(test, on_true, on_false) => {
                let test = self.condition(test)?;
                let (yes, no) = (self.new_label(), self.new_label());
                self.line(format_args!("br i1 {test}, label %{yes}, label %{no}"));
                self.branches([(yes, on_true), (no, on_false)]);
            }
            Statement::Switch(test, arms, otherwise) => {
                let (test, t) = self.value(test)?;
                let (ty, bits) = match (t.s, t.n) {
                    (Ty::Bool, None) => (t.ll(), 8),
                    (Ty::Int(int), None) => (t.ll(), int.width()),
                    _ => {
                        return refused(format!("it switches on a value of the type `{}`", t.ll()));
                    }
                };
                let last = self.new_label();
                let mut branches: Vec<(String, &'a Body)> = Vec::new();
                let (mut list, mut seen) = (String::new(), HashSet::new());
                for arm in arms {
                    let label = self.new_label();
                    for key in &arm.keys {
                        // The first arm that has a key wins, and no value has one that doesn't fit the type.
                        if key.checked_shr(bits).unwrap_or(0) == 0 && seen.insert(*key) {
                            write!(list, " {ty} {key}, label %{label}")
                                .expect("a string takes any text");
                        }
                    }
                    branches.push((label, &arm.body));
                }
                self.line(format_args!("switch {ty} {test}, label %{last} [{list} ]"));
                branches.push((last, otherwise));
                self.branches(branches);
            }
            Statement::Block(body) => {
                let end = self.new_label();
                self.scopes
                    .push(Scope::Block(end.clone(), Cell::new(false)));
                self.body(body);
                let left = self.scopes.pop();
                let is_left = matches!(left, Some(Scope::Block(_, is_used)) if is_used.get());
                let goes_on = !self.dead || is_left;
                self.jump(&end);
                if goes_on {
                    self.begin(&end);
                }
            }
            Statement::Loop(body) => {
                let top = self.new_label();
                self.jump(&top);
                self.begin(&top);
                self.scopes.push(Scope::Loop(top.clone()));
                self.body(body);
                self.scopes.pop();
                self.jump(&top);
            }
            Statement::Exit(depth) => self.exit(*depth)?,
            Statement::Return(operand) => self.finish(operand)?,
            Statement::Label(number) => {
                let found = self.labels.get(number);
                if found.is_some_and(|found| std::ptr::eq(*found, statement)) {
                    let label = format!("resume{number}");
                    self.jump(&label);
                    self.begin(&label);
                    self.written_labels.insert(*number);
                }
            }
            Statement::Abort(kind) => self.abort(*kind as u32),
            Statement::Unreachable => self.unreachable(),
        }
        Ok(())
    }

    /// Writes the branches that a jump was just made to.
    fn branches(&mut self, all: impl IntoIterator<Item = (String, &'a Body)>) {
        let end = self.new_label();
        let mut goes_on = false;
        for (label, body) in all {
            self.begin(&label);
            self.body(body);
            goes_on |= !self.dead;
            self.jump(&end);
        }
        if goes_on {
            self.begin(&end);
        }
    }

    /// Adds what a `WithWitness` has besides its body.
    fn open(&mut self, witness: C, terms: &'a [Term], variables: &[Ty]) -> Known<()> {
        let start = self.env.len();
        self.env.push(witness);
        self.env.extend(terms);
        for index in start..self.env.len() {
            self.unit.types.lookup(&self.env, index)?;
        }
        for ty in variables {
            let c = self.concrete(*ty)?;
            let (kind, layout) = (self.unit.kind(c)?, self.unit.types.layout(c)?);
            let at = self.scratch(layout.size.max(1), layout.align.max(8));
            self.held.push(Held { c, kind, at });
        }
        Ok(())
    }

    /// Leaves this many blocks and loops, and then ends the next one or runs it again.
    fn exit(&mut self, depth: u32) -> Known<()> {
        let (mut left, mut ended, mut to) = (depth, Vec::new(), None);
        for scope in self.scopes.iter().rev() {
            match scope {
                Scope::Storage(at, size) => ended.push((at.clone(), *size)),
                Scope::Block(..) | Scope::Loop(_) if left > 0 => left -= 1,
                Scope::Block(label, is_used) => {
                    is_used.set(true);
                    to = Some(label.clone());
                    break;
                }
                Scope::Loop(label) => {
                    to = Some(label.clone());
                    break;
                }
            }
        }
        let Some(to) = to else {
            return refused(format!("it leaves {depth} blocks, but isn't in as many"));
        };
        for (at, size) in ended {
            self.begin_or_end("end", &at, size);
        }
        self.jump(&to);
        Ok(())
    }

    fn bulk(&mut self, target: Local, op: BulkOp, sources: &[Operand]) -> Known<()> {
        let (to, from) = (self.argument(sources, 0)?.0, self.argument(sources, 1)?.0);
        let (size, _) = self.argument(sources, 2)?;
        match op {
            BulkOp::CopyBytes => self.transfer("memmove", &to, &from, &size),
            BulkOp::CopyNonoverlapping => self.transfer("memcpy", &to, &from, &size),
            BulkOp::FillBytes => self.fill(&to, &from, &size),
            BulkOp::CompareBytes => {
                let arguments = [("ptr", &*to), ("ptr", &*from), ("i64", &*size)];
                let found = self.intrinsic("memcmp", "i32", &arguments);
                let more = self.ins(format_args!("icmp sgt i32 {found}, 0"));
                let less = self.ins(format_args!("icmp slt i32 {found}, 0"));
                let more = self.ins(format_args!("zext i1 {more} to i8"));
                let less = self.ins(format_args!("zext i1 {less} to i8"));
                let order = self.ins(format_args!("sub i8 {more}, {less}"));
                self.set_value(target, order)?;
            }
        }
        Ok(())
    }

    // ---- Expressions

    /// A value for this local, whose own bytes may already have it.
    fn rvalue(&mut self, target: Local, rvalue: &Rvalue) -> Known<Val> {
        let Held { c, at: home, .. } = self.held(target)?;
        let types = &self.unit.types;
        let of = |s: String, ty: Ty| {
            types.check_alike(c, types.scalar(ty))?;
            Ok(Val { c, v: V::Value(s) })
        };
        match rvalue {
            Rvalue::Operand(source) => self.read(source),
            Rvalue::Unary(..)
            | Rvalue::Binary(..)
            | Rvalue::MulAdd(..)
            | Rvalue::Cast(..)
            | Rvalue::TruncatingCast(..)
            | Rvalue::SaturatingCast(..)
            | Rvalue::BitCast(..)
            | Rvalue::RoundingCast(..)
            | Rvalue::ChooseBits(..) => {
                let (s, ty) = self.arithmetic(rvalue, None)?;
                of(s, ty)
            }
            Rvalue::Construct(ty, variant, fields) => {
                let own = self.concrete(*ty)?;
                self.unit.types.check_alike(c, own)?;
                let layout = self.unit.types.layout(own)?;
                if layout.field_count(*variant) != Some(fields.len() as u64) {
                    return refused(format!(
                        "it makes a `{}` of the variant {variant} with {} fields, which that doesn't have",
                        self.unit.types.name(own),
                        fields.len()
                    ));
                }
                match self.unit.kind(own)? {
                    Kind::Empty => return Ok(Val { c, v: V::Empty }),
                    Kind::Value(t) => {
                        let mut all = String::from("poison");
                        for (index, field) in fields.iter().enumerate() {
                            let lane = layout.field(0, index as u64)?.1;
                            let val = self.read(field)?;
                            self.unit.types.check_alike(lane, val.c)?;
                            let V::Value(s) = val.v else {
                                unreachable!("a lane is a scalar");
                            };
                            all = self.ins(format_args!(
                                "insertelement {} {all}, {} {s}, i64 {index}",
                                t.ll(),
                                ll(t.s)
                            ));
                        }
                        return Ok(Val {
                            c,
                            v: V::Value(all),
                        });
                    }
                    Kind::Bytes => {}
                }
                // None of the fields is the target itself, since no type holds itself.
                for (index, field) in fields.iter().enumerate() {
                    let val = self.read(field)?;
                    let (by, ty) = layout.field(*variant, index as u64)?;
                    self.unit.types.check_alike(ty, val.c)?;
                    let to = self.moved(&home, by);
                    self.store(&to, &val, 1)?;
                }
                if let Some(Some(tag)) = layout.tags.get(*variant as usize) {
                    let to = self.moved(&home, layout.tag.0);
                    self.line(format_args!(
                        "store i{} {tag}, ptr {to}, align 1",
                        layout.tag.1 * 8
                    ));
                }
                if layout.untagged == Some(*variant) {
                    self.assume_no_tag(layout, &home);
                }
                Ok(Val {
                    c,
                    v: V::Bytes(home),
                })
            }
            Rvalue::Extract(source, variant, index) => {
                let val = self.read(source)?;
                let layout = self.unit.types.layout(val.c)?;
                let (by, ty) = layout.field(*variant, u64::from(*index))?;
                match (&val.v, self.unit.kind(val.c)?) {
                    (V::Bytes(at), _) => {
                        let is_from_caller = is_from_caller(at);
                        let at = self.moved(at, by);
                        if is_from_caller {
                            self.load(&at, ty, 1)
                        } else {
                            self.load_known(&at, ty, 1, Fact::Nothing)
                        }
                    }
                    (V::Value(s), Kind::Value(t)) => {
                        let lane =
                            self.ins(format_args!("extractelement {} {s}, i64 {index}", t.ll()));
                        of(lane, t.s)
                    }
                    _ => Ok(Val { c: ty, v: V::Empty }),
                }
            }
            Rvalue::VariantOf(source) => {
                let val = self.read(source)?;
                let layout = self.unit.types.layout(val.c)?;
                let at = self.in_memory(&val)?;
                of(self.variant(layout, &at, false), U32)
            }
            Rvalue::Load(place) => {
                let spot = self.place(place)?;
                let align = self.align_at(&spot)?;
                self.load(&spot.at, spot.c, align)
            }
            Rvalue::AddressOf(place) => of(self.place(place)?.at, Ty::RawPointer),
            Rvalue::VariantAt(place) => {
                let spot = self.place(place)?;
                let layout = self.unit.types.layout(spot.c)?;
                of(self.variant(layout, &spot.at, spot.is_aligned), U32)
            }
            Rvalue::SizeOf(ty) => of(self.size(self.concrete(*ty)?)?.to_string(), U64),
            Rvalue::AlignOf(ty) => {
                let layout = self.unit.types.layout(self.concrete(*ty)?)?;
                of(layout.align.to_string(), U64)
            }
            Rvalue::SizeFrom(source) => match self.witness(source)? {
                Witness::Known(own) => of(self.size(own)?.to_string(), U64),
                Witness::InTable(at) => of(self.extent(&at, 0), U64),
            },
            Rvalue::AlignFrom(source) => match self.witness(source)? {
                Witness::Known(own) => of(self.unit.types.layout(own)?.align.to_string(), U64),
                Witness::InTable(at) => of(self.extent(&at, 8), U64),
            },
            Rvalue::ConstValue(index) => {
                let own = self.unit.types.lookup(&self.env, *index)?;
                of(self.unit.types.as_const(own)?.to_string(), U64)
            }
            Rvalue::IsSame(a, b) => {
                let (a, b) = (self.witness(a)?, self.witness(b)?);
                if let (Witness::Known(a), Witness::Known(b)) = (&a, &b) {
                    return of(u8::from(a == b).to_string(), Ty::Bool);
                }
                let (a, b) = (self.table_address(a)?, self.table_address(b)?);
                let is_same = self.ins(format_args!("icmp eq ptr {a}, {b}"));
                let is_same = self.ins(format_args!("zext i1 {is_same} to i8"));
                of(is_same, Ty::Bool)
            }
            Rvalue::FunctionPointer(named) => {
                let pointer = self.callee(named)?;
                if let FunctionRef::Method(
                    GenericArg::FromTable(_) | GenericArg::TablePart(..),
                    ..,
                ) = named
                {
                    let is_missing = self.ins(format_args!("icmp eq ptr {pointer}, {TOO_DEEP}"));
                    self.abort_if(&is_missing, 3);
                }
                of(pointer, Ty::RawPointer)
            }
            Rvalue::CFunctionPointer(id) => of(self.unit.pointer_for_c(*id)?, Ty::RawPointer),
            Rvalue::TablePointer(index) => {
                let own = self.unit.types.lookup(&self.env, *index)?;
                of(self.unit.table(own)?, Ty::RawPointer)
            }
            Rvalue::StaticPointer(id) => of(self.unit.static_pointer(*id)?, Ty::RawPointer),
            Rvalue::ThreadLocalPointer(id) => {
                let (symbol, rounding) = self.unit.thread_local(*id)?;
                let at = self.intrinsic("llvm.threadlocal.address.p0", "ptr", &[("ptr", &symbol)]);
                let Some(align) = rounding else {
                    return of(at, Ty::RawPointer);
                };
                let past = self.moved(&at, align - 1);
                let mask = format!("-{align}");
                let rounded = self.intrinsic(
                    "llvm.ptrmask.p0.i64",
                    "ptr",
                    &[("ptr", &past), ("i64", &mask)],
                );
                of(rounded, Ty::RawPointer)
            }
            Rvalue::Intrinsic(name, operands) => self.built_in(target, name, operands),
        }
    }

    /// A number from the size and alignment that a part of a table points to.
    fn extent(&mut self, at: &str, by: u64) -> String {
        let at = self.moved(at, by);
        self.ins(format_args!(
            "load i64, ptr {at}, align 8, !invariant.load !{{}}"
        ))
    }

    /// An operand for `lanes` lanes, where a scalar stands for itself in each.
    pub(crate) fn lanes_of(&mut self, operand: &Operand, lanes: Option<u64>) -> Known<(String, T)> {
        let (s, t) = self.value(operand)?;
        if t.n == lanes {
            return Ok((s, t));
        }
        let (Some(n), None) = (lanes, t.n) else {
            return refused("a vector is given for a number, or one with other lanes is needed");
        };
        Ok((self.splat(&ll(t.s), &s, n), T { s: t.s, n: lanes }))
    }

    /// A vector whose lanes are all this.
    fn splat(&mut self, element: &str, s: &str, lanes: u64) -> String {
        let ty = format!("<{lanes} x {element}>");
        let one = self.ins(format_args!(
            "insertelement {ty} poison, {element} {s}, i64 0"
        ));
        self.ins(format_args!(
            "shufflevector {ty} {one}, {ty} poison, <{lanes} x i32> zeroinitializer"
        ))
    }

    /// An operator or a cast, on scalars or on lanes. Gives the scalar type of the result too.
    fn arithmetic(&mut self, rvalue: &Rvalue, lanes: Option<u64>) -> Known<(String, Ty)> {
        match rvalue {
            Rvalue::Operand(source) => {
                let (s, t) = self.lanes_of(source, lanes)?;
                Ok((s, t.s))
            }
            // LLVM's floats always have bits, so there is nothing to do but to name the other type.
            Rvalue::ChooseBits(format, source) => {
                let (s, t) = self.lanes_of(source, lanes)?;
                if t.s != Ty::MaybeNan(*format) {
                    let given = t.s;
                    return refused(format!("it chooses bits for a {given:?} as a {format:?}"));
                }
                Ok((s, Ty::Float(*format)))
            }
            Rvalue::Unary(op, _, a) => {
                let (a, t) = self.lanes_of(a, lanes)?;
                self.unary(*op, t, &a)
            }
            Rvalue::Binary(op, _, a, b) => self.binary_operator(*op, a, b, lanes),
            Rvalue::MulAdd(mode, _, a, b, c) => {
                let (a, t) = self.lanes_of(a, lanes)?;
                let ((b, u), (c, v)) = (self.lanes_of(b, lanes)?, self.lanes_of(c, lanes)?);
                let ty = float_result(*mode, &[t.s, u.s, v.s])?;
                Ok((self.mul_add(t, &a, &b, &c), ty))
            }
            Rvalue::Cast(_, to, source)
            | Rvalue::TruncatingCast(_, to, source)
            | Rvalue::SaturatingCast(_, to, source)
            | Rvalue::BitCast(_, to, source)
            | Rvalue::RoundingCast(_, _, to, source) => {
                let (a, t) = self.lanes_of(source, lanes)?;
                let to = self.concrete(*to)?;
                let Kind::Value(T { s: to, n: None }) = self.unit.kind(to)? else {
                    return refused(format!(
                        "it casts a number to `{}`",
                        self.unit.types.name(to)
                    ));
                };
                Ok((self.cast(rvalue, t, to, &a)?, to))
            }
            Rvalue::Intrinsic(name, operands) => self.simple_intrinsic(name, operands, lanes),
            other => self.meaningless(format_args!("{} in each lane", head(other))),
        }
    }

    /// An intrinsic that only computes, on scalars or on lanes. Gives the scalar type of the result too.
    fn simple_intrinsic(
        &mut self,
        name: &Intrinsic,
        operands: &[Operand],
        lanes: Option<u64>,
    ) -> Known<(String, Ty)> {
        let mut all = Vec::new();
        for operand in operands {
            all.push(self.lanes_of(operand, lanes)?);
        }
        let all: Vec<(&str, T)> = all.iter().map(|(s, t)| (s.as_str(), *t)).collect();
        let shape = T {
            s: Ty::RawPointer,
            n: lanes,
        };
        let (pointer, i64) = (shape.ll(), shape.wrap("i64"));
        let are = |types: &[&str]| all.iter().map(|(_, t)| t.ll()).eq(types.iter().copied());
        Ok(match (name, &all[..]) {
            (Intrinsic::FunnelShl | Intrinsic::FunnelShr, [(high, t), (low, v), (amount, u)])
                if t == v =>
            {
                let how = if matches!(name, Intrinsic::FunnelShl) {
                    "fshl"
                } else {
                    "fshr"
                };
                (self.funnel(how, *t, high, low, amount, u.s)?, t.s)
            }
            (Intrinsic::Select(_), [(test, t), (a, u), (b, _)]) => {
                let (i1, ty) = (t.wrap("i1"), u.ll());
                let test = self.ins(format_args!("trunc {} {test} to {i1}", t.ll()));
                let chosen = self.ins(format_args!("select {i1} {test}, {ty} {a}, {ty} {b}"));
                (chosen, u.s)
            }
            (Intrinsic::Offset, [(p, _), (n, _)]) if are(&[&pointer, &i64]) => {
                let moved = self.ins(format_args!("getelementptr i8, {pointer} {p}, {i64} {n}"));
                (moved, Ty::RawPointer)
            }
            (Intrinsic::Addr | Intrinsic::ExposeProvenance, [(p, _)]) if are(&[&pointer]) => {
                let address = self.ins(format_args!("ptrtoint {pointer} {p} to {i64}"));
                (address, U64)
            }
            (Intrinsic::WithAddr, [(p, _), (n, _)]) if are(&[&pointer, &i64]) => {
                let own = self.ins(format_args!("ptrtoint {pointer} {p} to {i64}"));
                let by = self.ins(format_args!("sub {i64} {n}, {own}"));
                let moved = self.ins(format_args!("getelementptr i8, {pointer} {p}, {i64} {by}"));
                (moved, Ty::RawPointer)
            }
            (Intrinsic::WithExposedProvenance, [(n, _)]) if are(&[&i64]) => {
                let found = self.ins(format_args!("inttoptr {i64} {n} to {pointer}"));
                (found, Ty::RawPointer)
            }
            _ => {
                let types: Vec<String> = all.iter().map(|(_, t)| t.ll()).collect();
                let place = if lanes.is_some() { " in each lane" } else { "" };
                let (name, types) = (head(name), types.join(", "));
                return self.meaningless(format_args!("{name} of ({types}){place}"));
            }
        })
    }

    fn built_in(&mut self, target: Local, name: &Intrinsic, operands: &[Operand]) -> Known<Val> {
        let Held { c, at: home, .. } = self.held(target)?;
        let empty = Ok(Val { c, v: V::Empty });
        let of = |s: String| Ok(Val { c, v: V::Value(s) });
        match name {
            Intrinsic::Wide(op, pair) => {
                let (_, t) = self.argument(operands, 0)?;
                let values = operands
                    .iter()
                    .map(|it| Ok(self.value(it)?.0))
                    .collect::<Known<Vec<_>>>()?;
                let (first, second) = self.wide(*op, t.s, &values)?;
                let layout = self.unit.types.layout(self.concrete(*pair)?)?;
                for (index, s) in [first, second].into_iter().enumerate() {
                    let (by, c) = layout.field(0, index as u64)?;
                    let to = self.moved(&home, by);
                    self.store(&to, &Val { c, v: V::Value(s) }, 1)?;
                }
                Ok(Val {
                    c,
                    v: V::Bytes(home),
                })
            }
            Intrinsic::FunnelShl
            | Intrinsic::FunnelShr
            | Intrinsic::Offset
            | Intrinsic::Addr
            | Intrinsic::ExposeProvenance
            | Intrinsic::WithAddr
            | Intrinsic::WithExposedProvenance => {
                let (s, ty) = self.simple_intrinsic(name, operands, None)?;
                self.check_scalar(c, ty)?;
                of(s)
            }
            Intrinsic::Select(_) => {
                let test = self.condition(operand_at(operands, 0)?)?;
                let (a, b) = (
                    self.read(operand_at(operands, 1)?)?,
                    self.read(operand_at(operands, 2)?)?,
                );
                match (&a.v, &b.v, self.unit.kind(a.c)?) {
                    (V::Value(x), V::Value(y), Kind::Value(t)) => {
                        let ty = t.ll();
                        of(self.ins(format_args!("select i1 {test}, {ty} {x}, {ty} {y}")))
                    }
                    (V::Bytes(x), V::Bytes(y), _) => {
                        let at = self.ins(format_args!("select i1 {test}, ptr {x}, ptr {y}"));
                        Ok(Val { c, v: V::Bytes(at) })
                    }
                    (V::Empty, V::Empty, _) => empty,
                    _ => refused("it selects between values of two types"),
                }
            }
            Intrinsic::Repeat(ty) => {
                let own = self.concrete(*ty)?;
                let layout = self.unit.types.layout(own)?;
                if layout.size == 0 {
                    return empty;
                }
                let Parts::Elements(element, size, count) = layout.parts else {
                    return refused(format!("`{}` has no elements", self.unit.types.name(own)));
                };
                let val = self.read(operand_at(operands, 0)?)?;
                match &val.v {
                    V::Value(s) if size == 1 => self.fill(&home, s, &layout.size.to_string()),
                    V::Value(s) if s == "0" || s == "null" => {
                        self.fill(&home, "0", &layout.size.to_string());
                    }
                    _ => {
                        let val = Val {
                            c: element,
                            v: val.v,
                        };
                        self.for_each_below(count, |me, index| {
                            let to = me.stepped(&home, size, index);
                            me.store(&to, &val, 1)
                        })?;
                    }
                }
                Ok(Val {
                    c,
                    v: V::Bytes(home),
                })
            }
            Intrinsic::BlackBox(_) => {
                let val = self.read(operand_at(operands, 0)?)?;
                self.hide(&val)
            }
            Intrinsic::Transmute(_, to) => {
                let val = self.read(operand_at(operands, 0)?)?;
                let own = self.concrete(*to)?;
                match (&val.v, self.unit.kind(val.c)?, self.unit.kind(own)?) {
                    (V::Value(s), Kind::Value(from), Kind::Value(to)) if from.ll() == to.ll() => {
                        of(s.clone())
                    }
                    (_, _, Kind::Empty) => empty,
                    _ => {
                        let at = self.in_memory(&val)?;
                        self.load(&at, own, 1)
                    }
                }
            }
            // This only asks for memory to be near, which nothing depends on.
            Intrinsic::Prefetch => empty,
            Intrinsic::SpinLoop => {
                let assembly = self.unit.target.spin_loop;
                self.line(format_args!(
                    "call void asm sideeffect \"{assembly}\", \"\"()"
                ));
                empty
            }
            Intrinsic::Distance => {
                let (a, b) = (self.argument(operands, 0)?.0, self.argument(operands, 1)?.0);
                let a = self.ins(format_args!("ptrtoint ptr {a} to i64"));
                let b = self.ins(format_args!("ptrtoint ptr {b} to i64"));
                of(self.ins(format_args!("sub i64 {a}, {b}")))
            }
            Intrinsic::MapPages => {
                let (n, _) = self.argument(operands, 0)?;
                of(self.intrinsic("rattle_map_pages", "ptr", &[("i64", &n)]))
            }
            Intrinsic::UnmapPages => {
                let (p, n) = (self.argument(operands, 0)?.0, self.argument(operands, 1)?.0);
                self.perform("rattle_unmap_pages", &[("ptr", &p), ("i64", &n)]);
                empty
            }
            Intrinsic::RemapPages => {
                let (p, n) = (self.argument(operands, 0)?.0, self.argument(operands, 1)?.0);
                let (m, _) = self.argument(operands, 2)?;
                let arguments = [("ptr", &*p), ("i64", &*n), ("i64", &*m)];
                of(self.intrinsic("rattle_remap_pages", "ptr", &arguments))
            }
            Intrinsic::AtomicLoad(asked, _) => {
                let (p, _) = self.argument(operands, 0)?;
                let Kind::Value(t) = self.unit.kind(c)? else {
                    return refused("it loads at once what isn't a number or a pointer");
                };
                let (order, align) = (order(*asked, Access::Load), self.size(c)?);
                of(self.ins(format_args!(
                    "load atomic {}, ptr {p} {order}, align {align}",
                    t.ll()
                )))
            }
            Intrinsic::AtomicStore(asked, _) => {
                let (p, _) = self.argument(operands, 0)?;
                let (s, t) = self.argument(operands, 1)?;
                let (order, align) = (
                    order(*asked, Access::Store),
                    self.size(self.unit.types.scalar(t.s))?,
                );
                self.line(format_args!(
                    "store atomic {} {s}, ptr {p} {order}, align {align}",
                    t.ll()
                ));
                empty
            }
            Intrinsic::Swap(asked, _) => {
                let (p, _) = self.argument(operands, 0)?;
                let (s, t) = self.argument(operands, 1)?;
                let order = order(*asked, Access::Update);
                of(self.ins(format_args!(
                    "atomicrmw xchg ptr {p}, {} {s} {order}",
                    t.ll()
                )))
            }
            Intrinsic::CompareExchange(asked, _) => {
                let (p, _) = self.argument(operands, 0)?;
                let (old, t) = self.argument(operands, 1)?;
                let (new, _) = self.argument(operands, 2)?;
                let (both, failed) = (order(*asked, Access::Update), order(*asked, Access::Load));
                let ty = t.ll();
                let pair = self.ins(format_args!(
                    "cmpxchg ptr {p}, {ty} {old}, {ty} {new} {both} {failed}"
                ));
                of(self.ins(format_args!("extractvalue {{ {ty}, i1 }} {pair}, 0")))
            }
            Intrinsic::Fetch(op, asked, _) => {
                let (p, _) = self.argument(operands, 0)?;
                let (s, t) = self.argument(operands, 1)?;
                let is_signed = matches!(t.s, Ty::Int(int) if int.is_signed());
                let order = order(*asked, Access::Update);
                if (*op, t.s) == (BinaryOp::BitNand, Ty::Bool) {
                    return of(self.fetch_nand_of_bool(&p, &s, order));
                }
                let how = match op {
                    BinaryOp::Add(_) => "add",
                    BinaryOp::Sub(_) => "sub",
                    BinaryOp::BitAnd => "and",
                    BinaryOp::BitOr => "or",
                    BinaryOp::BitXor => "xor",
                    BinaryOp::BitNand => "nand",
                    BinaryOp::Min(_) if is_signed => "min",
                    BinaryOp::Min(_) => "umin",
                    BinaryOp::Max(_) if is_signed => "max",
                    BinaryOp::Max(_) => "umax",
                    _ => return self.meaningless(format_args!("an atomic {op:?}")),
                };
                let old = self.ins(format_args!(
                    "atomicrmw {how} ptr {p}, {} {s} {order}",
                    t.ll()
                ));
                match self.unit.kind(c)? {
                    Kind::Value(own) if own.ll() == "ptr" && t.ll() == "i64" => {
                        of(self.ins(format_args!("inttoptr i64 {old} to ptr")))
                    }
                    _ => of(old),
                }
            }
            Intrinsic::Fence => {
                let order = order(Ordering::SeqCst, Access::Fence);
                // LLVM has no fence that orders nothing, since it would do nothing.
                if order != "monotonic" {
                    self.line(format_args!("fence {order}"));
                }
                empty
            }
            Intrinsic::Spawn => {
                let (f, p) = (self.argument(operands, 0)?.0, self.argument(operands, 1)?.0);
                let (n, _) = self.argument(operands, 2)?;
                let arguments = [("ptr", &*f), ("ptr", &*p), ("i64", &*n)];
                of(self.intrinsic("rattle_spawn", "i8", &arguments))
            }
            Intrinsic::Wait => {
                let (p, expected) = (self.argument(operands, 0)?.0, self.argument(operands, 1)?.0);
                let (has_limit, limit) = match operands.get(2) {
                    Some(limit) => ("1", self.value(limit)?.0),
                    None => ("0", "0".into()),
                };
                let arguments = [
                    ("ptr", &*p),
                    ("i32", &*expected),
                    ("i32", has_limit),
                    ("i64", &*limit),
                ];
                self.perform("rattle_wait", &arguments);
                empty
            }
            Intrinsic::Wake => {
                let (p, _) = self.argument(operands, 0)?;
                let count = match operands.get(1) {
                    Some(count) => self.value(count)?.0,
                    None => "-1".into(),
                };
                self.perform("rattle_wake", &[("ptr", &p), ("i32", &count)]);
                empty
            }
            Intrinsic::SystemCall(call) => {
                let name = call.0.as_str();
                if !has_system_call(name) {
                    return self.unsupported(format_args!("the system call `{name}`"));
                }
                let mut values = Vec::new();
                for operand in operands {
                    let (s, t) = self.value(operand)?;
                    values.push(match t.s {
                        Ty::RawPointer | Ty::NonNull => {
                            self.ins(format_args!("ptrtoint ptr {s} to i64"))
                        }
                        Ty::Int(IntTy::U64 | IntTy::I64) => s,
                        Ty::Int(int) if int.is_signed() => {
                            self.ins(format_args!("sext {} {s} to i64", t.ll()))
                        }
                        _ => self.ins(format_args!("zext {} {s} to i64", t.ll())),
                    });
                }
                let arguments: Vec<(&str, &str)> =
                    values.iter().map(|s| ("i64", s.as_str())).collect();
                of(self.intrinsic(&format!("rattle_sys_{name}"), "i64", &arguments))
            }
        }
    }

    /// Puts `not (old && operand)` in the place of a `bool`, and gives the old one. LLVM's `nand` would also set
    /// the bits that a `bool` doesn't have. Each value of the operand makes this another operation that LLVM
    /// has: one changes the old value, and the other always puts `true` in its place.
    fn fetch_nand_of_bool(&mut self, at: &str, operand: &str, order: &str) -> String {
        let home = self.scratch(1, 1);
        let (changes, sets, end) = (self.new_label(), self.new_label(), self.new_label());
        let test = self.ins(format_args!("trunc i8 {operand} to i1"));
        self.line(format_args!(
            "br i1 {test}, label %{changes}, label %{sets}"
        ));
        for (label, how) in [(changes, "xor"), (sets, "xchg")] {
            self.begin(&label);
            let old = self.ins(format_args!("atomicrmw {how} ptr {at}, i8 1 {order}"));
            self.line(format_args!("store i8 {old}, ptr {home}, align 1"));
            self.jump(&end);
        }
        self.begin(&end);
        self.ins(format_args!("load i8, ptr {home}, align 1"))
    }

    /// Does something for each number below a count, which isn't 0. That is told the number.
    pub(crate) fn for_each_below(
        &mut self,
        count: u64,
        each: impl FnOnce(&mut Self, &str) -> Known<()>,
    ) -> Known<()> {
        let counter = self.scratch(8, 8);
        self.line(format_args!("store i64 0, ptr {counter}, align 8"));
        let (top, end) = (self.new_label(), self.new_label());
        self.jump(&top);
        self.begin(&top);
        let index = self.ins(format_args!("load i64, ptr {counter}, align 8"));
        each(self, &index)?;
        let next = self.ins(format_args!("add i64 {index}, 1"));
        self.line(format_args!("store i64 {next}, ptr {counter}, align 8"));
        let has_more = self.ins(format_args!("icmp ult i64 {next}, {count}"));
        self.line(format_args!("br i1 {has_more}, label %{top}, label %{end}"));
        self.begin(&end);
        Ok(())
    }
}

/// Whether a value lies where a parameter was passed by its address. LLVM turns all other memory that values are in into
/// registers. There, a load that says that an address isn't null would become an assumption, and each of those keeps LLVM from
/// computing addresses in another way. Products of matrices then took 25% more instructions at `-O1`.
fn is_from_caller(at: &str) -> bool {
    at.starts_with("%a")
}

/// One of an operation's operands.
fn operand_at(operands: &[Operand], index: usize) -> Known<&Operand> {
    match operands.get(index) {
        Some(operand) => Ok(operand),
        None => refused(format!("an operation lacks its operand {index}")),
    }
}
