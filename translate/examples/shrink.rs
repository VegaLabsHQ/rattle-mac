//! Makes smaller programs of one that shows a fault, for `judge/mir/reduce.ts`. The programs are files as `translate programs`
//! takes them. Whether a smaller one still shows the fault, or means anything at all, is for others to find out.
//!
//! `shrink show FILE` prints a program, and how many statements it has.
//! `shrink edits FILE runs SIZE|returns|unwraps|links|constants` lists changes that make it smaller or simpler, one in each
//! line.
//! `shrink make FILE FOLDER` reads lines `NAME EDIT...`, and writes `FOLDER/NAME.mir` with all these edits for each. It leaves
//! out the functions and declarations that nothing refers to then.
//!
//! An edit names a function by its place in the file, and then a statement by its number in that function, or a parameter. A
//! statement has its number before those in its own bodies. All programs that edits make have the right types.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;
use std::{env, fs, io, mem};
use translate::file::program::{self, MAGIC, MAIN};
use translate::mir::{
    Body, Declaration, Entry, Function, FunctionRef, GenericArg, Generics, Impl, ItemId, Local,
    Mask, Operand, Pack, Place, Projection, Rvalue, Statement, Term, TermIndex, Ty, VectorOp,
};

/// The interpreter runs the second of these in place of the first, which overflows the stack. They are `Fixed::Overflow`
/// and `Fixed::Abort` in `compiler/backend/codegen/baseline/tests/programs/src/program.rt`.
const OVERFLOW: ItemId = ItemId(13 << 10);
const ABORT: ItemId = ItemId(14 << 10);

#[derive(Clone)]
struct Program {
    functions: Vec<(ItemId, Function)>,
    declarations: Vec<(ItemId, Declaration)>,
}

impl Program {
    fn read(path: &Path) -> Result<Self, String> {
        let failed = |why: String| format!("{}: {why}", path.display());
        let bytes = fs::read(path).map_err(|error| failed(error.to_string()))?;
        let bodies = program::read(&bytes).map_err(|bad| failed(bad.0))?;
        let functions = bodies.functions.into_iter();
        let own = Program {
            functions: functions
                .filter_map(|it| Some((it.id, it.function?)))
                .collect(),
            declarations: (bodies.declarations.into_iter())
                .map(|it| (it.id, it.declaration))
                .collect(),
        };
        if own.to_bytes() != bytes {
            return Err(failed("it isn't written as it was read".into()));
        }
        Ok(own)
    }

    fn to_bytes(&self) -> Vec<u8> {
        fn add<T: Pack>(items: &[(ItemId, T)], out: &mut Vec<u8>) {
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for (id, item) in items {
                let mut own = Vec::new();
                item.write(&mut own);
                id.write(out);
                out.extend_from_slice(&(own.len() as u32).to_le_bytes());
                out.extend_from_slice(&own);
            }
        }
        let mut out = MAGIC.to_vec();
        add(&self.functions, &mut out);
        add(&self.declarations, &mut out);
        out
    }

    /// Gives the ids in each item, as often as they are there.
    fn uses(&self) -> HashMap<ItemId, Vec<ItemId>> {
        // The text of an item has each id that is in it, after a `#`.
        let ids_in = |text: String| -> Vec<ItemId> {
            let parts = text.split('#').skip(1);
            parts
                .filter_map(|part| u64::from_str_radix(part.get(..16)?, 16).ok())
                .map(ItemId)
                .collect()
        };
        let functions = (self.functions.iter()).map(|(id, it)| (*id, ids_in(format!("{it:?}"))));
        let declarations =
            (self.declarations.iter()).map(|(id, it)| (*id, ids_in(format!("{it:?}"))));
        functions.chain(declarations).collect()
    }

    fn impls(&self) -> HashMap<ItemId, Impl> {
        let impls = self.declarations.iter().filter_map(|(id, it)| match it {
            Declaration::Impl(it) => Some((*id, it.clone())),
            _ => None,
        });
        impls.collect()
    }

    /// Leaves out what `main` doesn't refer to, even indirectly.
    fn prune(&mut self) {
        let mut uses = self.uses();
        uses.entry(OVERFLOW).or_default().push(ABORT);
        let (mut found, mut queue) = (HashSet::from([MAIN]), VecDeque::from([MAIN]));
        while let Some(id) = queue.pop_front() {
            for used in uses.get(&id).into_iter().flatten() {
                if found.insert(*used) {
                    queue.push_back(*used);
                }
            }
        }
        self.functions.retain(|(id, _)| found.contains(id));
        self.declarations.retain(|(id, _)| found.contains(id));
    }
}

// ---- The parts of a statement

/// The bodies that a statement has.
fn bodies_of(statement: &mut Statement) -> Vec<&mut Body> {
    match statement {
        Statement::WithStorage(_, _, body)
        | Statement::WithWitness(.., body)
        | Statement::Block(body)
        | Statement::Loop(body) => vec![body],
        Statement::Cond(_, on_true, on_false) => vec![on_true, on_false],
        Statement::Switch(_, arms, otherwise) => {
            let arms = arms.iter_mut().map(|arm| &mut arm.body);
            arms.chain([otherwise]).collect()
        }
        _ => Vec::new(),
    }
}

type Each<'a> = &'a mut dyn FnMut(&mut Operand);

fn of_generic(argument: &mut GenericArg, each: Each) {
    if let GenericArg::FromTable(it) | GenericArg::TablePart(it, _) = argument {
        each(it);
    }
}

fn of_callee(callee: &mut FunctionRef, each: Each) {
    match callee {
        FunctionRef::Function(_, arguments) => {
            (arguments.iter_mut()).for_each(|it| of_generic(it, each));
        }
        FunctionRef::Method(witness, _, _, arguments) => {
            of_generic(witness, each);
            (arguments.iter_mut()).for_each(|it| of_generic(it, each));
        }
        FunctionRef::Indirect(it) | FunctionRef::IndirectC(it) => each(it),
    }
}

fn of_place(place: &mut Place, each: Each) {
    each(&mut place.pointer);
    for projection in &mut place.projections {
        if let Projection::Element(it) | Projection::Further(it) = projection {
            each(it);
        }
    }
}

fn of_rvalue(rvalue: &mut Rvalue, each: Each) {
    match rvalue {
        Rvalue::Operand(a)
        | Rvalue::Unary(_, _, a)
        | Rvalue::Cast(_, _, a)
        | Rvalue::TruncatingCast(_, _, a)
        | Rvalue::SaturatingCast(_, _, a)
        | Rvalue::BitCast(_, _, a)
        | Rvalue::RoundingCast(_, _, _, a)
        | Rvalue::ChooseBits(_, a)
        | Rvalue::Extract(a, _, _)
        | Rvalue::VariantOf(a) => each(a),
        Rvalue::Binary(_, _, a, b) => [a, b].into_iter().for_each(each),
        Rvalue::MulAdd(_, _, a, b, c) => [a, b, c].into_iter().for_each(each),
        Rvalue::Construct(_, _, all) | Rvalue::Intrinsic(_, all) => all.iter_mut().for_each(each),
        Rvalue::Load(place) | Rvalue::AddressOf(place) | Rvalue::VariantAt(place) => {
            of_place(place, each);
        }
        Rvalue::SizeFrom(it) | Rvalue::AlignFrom(it) => of_generic(it, each),
        Rvalue::IsSame(a, b) => {
            of_generic(a, each);
            of_generic(b, each);
        }
        Rvalue::FunctionPointer(callee) => of_callee(callee, each),
        Rvalue::SizeOf(_)
        | Rvalue::AlignOf(_)
        | Rvalue::ConstValue(_)
        | Rvalue::CFunctionPointer(_)
        | Rvalue::TablePointer(_)
        | Rvalue::StaticPointer(_)
        | Rvalue::ThreadLocalPointer(_) => {}
    }
}

fn of_mask(mask: &mut Mask, each: Each) {
    let (Mask::TrueLanes(it) | Mask::TopBits(it) | Mask::SetBits(it) | Mask::FirstLanes(it)) = mask;
    each(it);
}

fn of_vector(op: &mut VectorOp, each: Each) {
    match op {
        VectorOp::EachLane(rvalue) | VectorOp::AllOnesIf(rvalue) => of_rvalue(rvalue, each),
        VectorOp::LaneIndices => {}
        VectorOp::ToBools(mask) => of_mask(mask, each),
        VectorOp::ToBitmask(a)
        | VectorOp::FromArray(a)
        | VectorOp::ToArray(a)
        | VectorOp::Reinterpret(a)
        | VectorOp::Sha256Schedule(a) => each(a),
        VectorOp::Fold(_, a, b)
        | VectorOp::GetLane(a, b)
        | VectorOp::Shuffle(a, b, _)
        | VectorOp::Swizzle(_, a, b)
        | VectorOp::Sha256Rounds(a, b) => [a, b].into_iter().for_each(each),
        VectorOp::SetLane(a, b, c) | VectorOp::ShuffleBy(a, b, c) => {
            [a, b, c].into_iter().for_each(each);
        }
        VectorOp::Select(mask, a, b)
        | VectorOp::MaskedLoad(mask, a, b)
        | VectorOp::Gather(mask, a, b)
        | VectorOp::MaskedStore(mask, a, b)
        | VectorOp::Scatter(mask, a, b) => {
            of_mask(mask, each);
            [a, b].into_iter().for_each(each);
        }
    }
}

/// Goes through the operands of a statement, but not through those of statements in it.
fn each_operand(statement: &mut Statement, each: Each) {
    match statement {
        Statement::Assign(_, rvalue) => of_rvalue(rvalue, each),
        Statement::Store(place, it) => {
            of_place(place, each);
            each(it);
        }
        Statement::Vector(_, op) => of_vector(op, each),
        Statement::Bulk(_, _, all) => all.iter_mut().for_each(each),
        Statement::Call(_, callee, all) => {
            of_callee(callee, each);
            all.iter_mut().for_each(each);
        }
        Statement::ReadConstant(_, it, _, _) => of_generic(it, each),
        Statement::WithWitness(it, ..)
        | Statement::Cond(it, ..)
        | Statement::Switch(it, ..)
        | Statement::Return(it) => each(it),
        Statement::WithStorage(..)
        | Statement::Block(_)
        | Statement::Loop(_)
        | Statement::Exit(_)
        | Statement::Label(_)
        | Statement::Abort(_)
        | Statement::Unreachable => {}
    }
}

/// The local that a statement gives a value.
fn target_of(statement: &Statement) -> Option<Local> {
    match statement {
        Statement::Assign(it, _)
        | Statement::Vector(it, _)
        | Statement::Bulk(it, ..)
        | Statement::Call(it, ..)
        | Statement::ReadConstant(it, ..)
        | Statement::WithStorage(it, ..) => Some(*it),
        _ => None,
    }
}

/// Goes through all statements of a body, with those inside others.
fn each_statement(body: &mut Body, each: &mut dyn FnMut(&mut Statement)) {
    for statement in body {
        each(statement);
        for inner in bodies_of(statement) {
            each_statement(inner, each);
        }
    }
}

// ---- What a function's locals are for

#[derive(Default)]
struct Uses {
    /// The locals that are operands.
    reads: HashSet<Local>,
    /// How often each local gets a value.
    writes: HashMap<Local, usize>,
    /// What each local is made from, and how many locals got a value before it.
    sources: HashMap<Local, (usize, Rvalue)>,
}

impl Uses {
    fn of(function: &mut Function) -> Uses {
        let mut uses = Uses::default();
        if let Entry::Resume(place, local, _) = &mut function.entry {
            of_place(place, &mut |it| uses.read(it));
            *uses.writes.entry(*local).or_default() += 1;
        }
        let mut count = 0;
        each_statement(&mut function.body, &mut |statement| {
            if let Some(local) = target_of(statement) {
                *uses.writes.entry(local).or_default() += 1;
                count += 1;
            }
            if let Statement::Assign(local, rvalue) = statement {
                uses.sources.insert(*local, (count, rvalue.clone()));
            }
            each_operand(statement, &mut |it| uses.read(it));
        });
        uses
    }

    fn read(&mut self, operand: &Operand) {
        if let Operand::Copy(local) = operand {
            self.reads.insert(*local);
        }
    }

    /// What a local is made from, if nothing else gives it a value.
    fn source(&self, local: Local) -> Option<&Rvalue> {
        let (_, source) = self.sources.get(&local)?;
        (self.writes.get(&local) == Some(&1)).then_some(source)
    }

    /// Where a local gets its value, among all. Those that don't get theirs from a plain assignment come before all others.
    fn order(&self, local: Local) -> usize {
        self.sources.get(&local).map_or(0, |(order, _)| *order)
    }
}

// ---- Edits

/// What to do with a function's statements.
#[derive(Default)]
struct Edits {
    /// Those to leave out, with all that is in them.
    removed: HashSet<usize>,
    /// Those to put one of their own bodies in place of, by its position.
    unwrapped: HashMap<usize, usize>,
    /// The operands to change, by their positions.
    operands: HashMap<usize, Vec<(usize, Change)>>,
    /// The calls to change so that they name the function, or the table that has it.
    named: HashSet<usize>,
    /// Those to return a constant in place of, and of all that follow them.
    returned: HashSet<usize>,
}

/// What an operand becomes.
#[derive(Clone, Copy)]
enum Change {
    /// A constant of the same type, with these bits.
    Constant(u64),
    /// One of the operands that it is made from, by its position. That one has the same type.
    Source(usize),
}

const NOTHING: Operand = Operand::Constant(Ty::Unit, 0);

fn is_number(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Bool | Ty::Usize | Ty::Isize | Ty::Int(_) | Ty::Float(_) | Ty::MaybeNan(_)
    )
}

/// The type of an operand, if it is one that a constant can have.
fn type_of(operand: &Operand, locals: &[Ty]) -> Option<Ty> {
    let ty = match operand {
        Operand::Copy(local) => *locals.get(*local as usize)?,
        Operand::Constant(ty, _) | Operand::WideConstant(ty, _) => *ty,
    };
    is_number(ty).then_some(ty)
}

/// What is known of a function while its statements change: the types of its locals, what these are for, and its terms.
struct Known<'a> {
    types: Vec<Ty>,
    result: Ty,
    uses: Uses,
    generics: Generics,
    impls: &'a HashMap<ItemId, Impl>,
}

impl<'a> Known<'a> {
    fn of(function: &mut Function, impls: &'a HashMap<ItemId, Impl>) -> Self {
        Known {
            types: [&function.parameters[..], &function.variables[..]].concat(),
            result: function.result,
            uses: Uses::of(function),
            generics: function.generics.clone(),
            impls,
        }
    }

    /// The operands that one is made from and that have its type. Each comes with its position. They got their values
    /// before it, so that going from one to the next comes to an end.
    fn sources(&self, operand: &Operand) -> Vec<(usize, Operand)> {
        let Operand::Copy(local) = operand else {
            return Vec::new();
        };
        let Some(mut source) = self.uses.source(*local).cloned() else {
            return Vec::new();
        };
        let type_of = |it: &Operand| match it {
            Operand::Copy(local) => self.types.get(*local as usize).copied(),
            Operand::Constant(ty, _) | Operand::WideConstant(ty, _) => Some(*ty),
        };
        let mut all = Vec::new();
        of_rvalue(&mut source, &mut |it| all.push(*it));
        let own = self.uses.order(*local);
        let is_older =
            |it: &Operand| !matches!(it, Operand::Copy(it) if self.uses.order(*it) >= own);
        let is_same = |it: &Operand| type_of(it).is_some() && type_of(it) == type_of(operand);
        (all.into_iter().enumerate())
            .filter(|(_, it)| is_older(it) && is_same(it))
            .collect()
    }

    /// What a call could name in place of a pointer to a function or to a table, or of a method.
    fn callee(&self, callee: &FunctionRef) -> Option<FunctionRef> {
        match callee {
            FunctionRef::Indirect(Operand::Copy(local)) => match self.uses.source(*local)? {
                Rvalue::FunctionPointer(it @ FunctionRef::Function(..)) => Some(it.clone()),
                _ => None,
            },
            FunctionRef::Method(GenericArg::FromTable(Operand::Copy(local)), id, index, more) => {
                let Rvalue::TablePointer(term) = self.uses.source(*local)? else {
                    return None;
                };
                let table = GenericArg::Known(*term);
                Some(FunctionRef::Method(table, *id, *index, more.clone()))
            }
            FunctionRef::Method(GenericArg::Known(term), id, index, more) => {
                let own = term.checked_sub(self.generics.parameter_count)?;
                let Some(Term::Impl(found, given)) = self.generics.terms.get(own as usize) else {
                    return None;
                };
                let found = self.impls.get(found).filter(|it| it.trait_id == *id)?;
                let method = found.methods.get(*index as usize)?;
                // Those of the impl's own terms would have to become terms here.
                let argument = |at: &TermIndex| given.get(*at as usize).copied();
                let known: Option<Vec<TermIndex>> = method.arguments.iter().map(argument).collect();
                let known = known?.into_iter().map(GenericArg::Known);
                let arguments = known.chain(more.iter().copied()).collect();
                Some(FunctionRef::Function(method.function, arguments))
            }
            _ => None,
        }
    }

    /// What the function can return without computing it.
    fn plain_result(&self) -> Option<Operand> {
        let can_be = self.result == Ty::Unit || is_number(self.result);
        can_be.then_some(Operand::Constant(self.result, 0))
    }
}

fn edit_body(body: &mut Body, edits: &Edits, known: &Known, number: &mut usize) {
    let mut has_returned = false;
    for mut statement in mem::take(body) {
        let own = *number;
        *number += 1;
        for inner in bodies_of(&mut statement) {
            edit_body(inner, edits, known, number);
        }
        if has_returned || edits.removed.contains(&own) {
            continue;
        }
        if edits.returned.contains(&own)
            && let Some(result) = known.plain_result()
        {
            body.push(Statement::Return(result));
            has_returned = true;
            continue;
        }
        if let Some(which) = edits.unwrapped.get(&own) {
            if let Some(inner) = bodies_of(&mut statement).into_iter().nth(*which) {
                body.append(inner);
            }
            continue;
        }
        if let Some(changes) = edits.operands.get(&own) {
            let mut position = 0;
            each_operand(&mut statement, &mut |operand| {
                for (_, change) in changes.iter().filter(|(at, _)| *at == position) {
                    let changed = match change {
                        Change::Constant(bits) => {
                            type_of(operand, &known.types).map(|ty| Operand::Constant(ty, *bits))
                        }
                        Change::Source(which) => (known.sources(operand).into_iter())
                            .find_map(|(at, it)| (at == *which).then_some(it)),
                    };
                    *operand = changed.unwrap_or(*operand);
                }
                position += 1;
            });
        }
        if let Statement::Call(_, callee, _) = &mut statement
            && edits.named.contains(&own)
            && let Some(named) = known.callee(callee)
        {
            *callee = named;
        }
        body.push(statement);
    }
}

fn parse(edit: &str) -> Option<(usize, usize, Vec<usize>, &str)> {
    let mut parts = edit.split(':');
    let kind = parts.next()?;
    let mut numbers = Vec::new();
    for part in parts {
        numbers.push(part.parse().ok()?);
    }
    let [function, statement, rest @ ..] = &numbers[..] else {
        return None;
    };
    Some((*function, *statement, rest.to_vec(), kind))
}

/// A part of what a function takes or gives, which nothing needs if its type can become `Unit`.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Parameter(usize),
    Result,
}

/// The functions whose types may change, since all that is done with them is that they are called by their names.
fn only_called(program: &mut Program) -> HashSet<ItemId> {
    let mut left: HashMap<ItemId, usize> = HashMap::new();
    for id in program.uses().into_values().flatten() {
        *left.entry(id).or_default() += 1;
    }
    for (_, function) in &mut program.functions {
        each_statement(&mut function.body, &mut |statement| {
            if let Statement::Call(_, FunctionRef::Function(id, _), _) = statement
                && let Some(count) = left.get_mut(id)
            {
                *count -= 1;
            }
        });
    }
    let others = left.into_iter().filter(|(id, count)| {
        // The interpreter takes one of these for the other, so they must have the same type.
        *count == 0 && *id != OVERFLOW && *id != ABORT
    });
    others.map(|(id, _)| id).collect()
}

/// Lists the parts of functions that nothing needs, with the position of each function.
fn useless_parts(program: &mut Program) -> Vec<(usize, Part)> {
    let free = only_called(program);
    let mut needed: HashSet<ItemId> = HashSet::new();
    let mut parts = Vec::new();
    for (index, (id, function)) in program.functions.iter_mut().enumerate() {
        let uses = Uses::of(function);
        let count = function.parameters.len() + function.variables.len();
        each_statement(&mut function.body, &mut |statement| {
            if let Statement::Call(local, FunctionRef::Function(callee, _), _) = statement
                && (uses.reads.contains(local)
                    || uses.writes[local] > 1
                    || *local as usize >= count)
            {
                needed.insert(*callee);
            }
        });
        if !free.contains(id) {
            continue;
        }
        for (position, ty) in function.parameters.iter().enumerate() {
            let local = position as Local;
            if *ty != Ty::Unit && !uses.reads.contains(&local) && !uses.writes.contains_key(&local)
            {
                parts.push((index, Part::Parameter(position)));
            }
        }
        if function.result != Ty::Unit {
            parts.push((index, Part::Result));
        }
    }
    parts.retain(|(index, part)| {
        *part != Part::Result || !needed.contains(&program.functions[*index].0)
    });
    parts
}

/// Changes the type of a part to `Unit`, in the function and where it is called.
fn drop_part(program: &mut Program, index: usize, part: Part) {
    let (id, function) = &mut program.functions[index];
    let id = *id;
    match part {
        Part::Parameter(position) => function.parameters[position] = Ty::Unit,
        Part::Result => {
            function.result = Ty::Unit;
            each_statement(&mut function.body, &mut |statement| {
                if let Statement::Return(value) = statement {
                    *value = NOTHING;
                }
            });
        }
    }
    for (_, function) in &mut program.functions {
        let mut targets = Vec::new();
        each_statement(&mut function.body, &mut |statement| {
            if let Statement::Call(local, FunctionRef::Function(callee, _), arguments) = statement
                && *callee == id
            {
                match part {
                    Part::Parameter(position) => arguments[position] = NOTHING,
                    Part::Result => targets.push(*local as usize),
                }
            }
        });
        let (parameters, variables) = (&mut function.parameters, &mut function.variables);
        for local in targets {
            variables[local - parameters.len()] = Ty::Unit;
        }
    }
}

/// Changes the terms and the variables of a function that nothing in it refers to, so that they refer to nothing either.
/// Tells whether there were any.
fn clear_unused(function: &mut Function) -> bool {
    let mut is_open = false;
    each_statement(&mut function.body, &mut |it| {
        is_open |= matches!(it, Statement::WithWitness(..));
    });
    if is_open {
        // Its terms may refer to the function's in any way.
        return false;
    }
    let mut is_changed = false;
    let uses = Uses::of(function);
    for (index, ty) in function.variables.iter_mut().enumerate() {
        let local = (function.parameters.len() + index) as Local;
        if *ty != Ty::Unit && !uses.reads.contains(&local) && !uses.writes.contains_key(&local) {
            (*ty, is_changed) = (Ty::Unit, true);
        }
    }
    // The text of a part has each term that is in it as a number, which nothing but these comes before.
    let mut queue: Vec<usize> = Vec::new();
    let own = (
        &function.parameters,
        function.result,
        &function.variables,
        &function.entry,
    );
    let text = format!("{own:?} {:?}", function.body);
    for before in ["Term(", "Known(", "TablePointer(", "ConstValue("] {
        let parts = text.split(before).skip(1);
        queue.extend(parts.filter_map(first_number));
    }
    let parameters = function.generics.parameter_count as usize;
    let mut found: HashSet<usize> = HashSet::new();
    while let Some(index) = queue.pop() {
        if let Some(term) = index
            .checked_sub(parameters)
            .and_then(|it| function.generics.terms.get(it))
            && found.insert(index)
        {
            // Some of these are other numbers, and keep more than they have to.
            let text = format!("{term:?}");
            queue.extend(text.split(['(', '[', ' ']).filter_map(first_number));
        }
    }
    for (index, term) in function.generics.terms.iter_mut().enumerate() {
        if !found.contains(&(parameters + index)) && !matches!(term, Term::Type(Ty::Unit)) {
            (*term, is_changed) = (Term::Type(Ty::Unit), true);
        }
    }
    is_changed
}

/// The number that a text starts with.
fn first_number(text: &str) -> Option<usize> {
    let end = text
        .find(|it: char| !it.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().ok()
}

/// Makes a program with these edits. It leaves those out that another one makes impossible.
fn edited(program: &Program, edits: &[&str]) -> Result<Program, String> {
    let mut own: HashMap<usize, Edits> = HashMap::new();
    let (mut parts, mut starts, mut cleared) = (Vec::new(), Vec::new(), Vec::new());
    for edit in edits {
        let bad = || format!("{edit:?} is no edit");
        let (function, statement, rest, kind) = parse(edit).ok_or_else(bad)?;
        let to = own.entry(function).or_default();
        match (kind, &rest[..]) {
            ("remove", [end]) => to.removed.extend(statement..*end),
            ("unwrap", [which]) => drop(to.unwrapped.insert(statement, *which)),
            ("constant" | "source", [position, value]) => {
                let change = match kind {
                    "constant" => Change::Constant(*value as u64),
                    _ => Change::Source(*value),
                };
                let all = to.operands.entry(statement).or_default();
                all.push((*position, change));
            }
            ("name", []) => drop(to.named.insert(statement)),
            ("return", []) => drop(to.returned.insert(statement)),
            ("start", []) => starts.push(function),
            ("clear", []) => cleared.push(function),
            ("parameter", []) => parts.push((function, Part::Parameter(statement))),
            ("result", []) => parts.push((function, Part::Result)),
            _ => return Err(bad()),
        }
    }
    let mut out = program.clone();
    let impls = program.impls();
    for (index, edits) in own {
        let Some((_, function)) = out.functions.get_mut(index) else {
            return Err(format!("there is no function {index}"));
        };
        let known = Known::of(function, &impls);
        edit_body(&mut function.body, &edits, &known, &mut 0);
    }
    for index in starts {
        out.functions[index].1.entry = Entry::Start;
    }
    for (index, part) in parts {
        if useless_parts(&mut out).contains(&(index, part)) {
            drop_part(&mut out, index, part);
        }
    }
    for index in cleared {
        clear_unused(&mut out.functions[index].1);
    }
    out.prune();
    Ok(out)
}

/// How many statements there are, with those inside others.
fn count(body: &mut Body) -> usize {
    let inside = |it: &mut Statement| bodies_of(it).into_iter().map(count).sum::<usize>();
    body.iter_mut().map(|it| 1 + inside(it)).sum()
}

/// Takes the statements of a body, each by its number and that of the next, and whether the last of them returns.
type EachBody<'a> = &'a mut dyn FnMut(&[(usize, usize)], bool);

/// Lists the edits of a kind. Each has how many statements fewer the program then has.
fn list(program: &mut Program, kind: &str, size: usize) -> Vec<(usize, String)> {
    fn visit(
        body: &mut Body,
        number: &mut usize,
        run: EachBody,
        each: &mut dyn FnMut(usize, &mut Statement),
    ) {
        let mut own = Vec::new();
        for statement in body.iter_mut() {
            let start = *number;
            *number += 1;
            each(start, statement);
            for inner in bodies_of(statement) {
                visit(inner, number, run, each);
            }
            own.push((start, *number));
        }
        run(&own, matches!(body.last(), Some(Statement::Return(_))));
    }
    let mut out = Vec::new();
    if kind == "links" {
        for (index, part) in useless_parts(program) {
            let edit = match part {
                Part::Parameter(position) => format!("parameter:{index}:{position}"),
                Part::Result => format!("result:{index}:0"),
            };
            out.push((0, edit));
        }
    }
    let impls = program.impls();
    for (index, (_, function)) in program.functions.iter_mut().enumerate() {
        if kind == "links" && matches!(function.entry, Entry::Resume(..)) {
            out.push((0, format!("start:{index}:0")));
        }
        if kind == "links" && clear_unused(&mut function.clone()) {
            out.push((0, format!("clear:{index}:0")));
        }
        let known = Known::of(function, &impls);
        let mut runs = Vec::new();
        let mut others = Vec::new();
        let mut run = |own: &[(usize, usize)], returns: bool| {
            if kind == "returns" && known.plain_result().is_some() {
                // One that is a return itself stays.
                let end = own.last().map_or(0, |(_, end)| *end);
                let last = own.len() - usize::from(returns);
                for (start, _) in &own[..last] {
                    runs.push((end - start - 1, format!("return:{index}:{start}")));
                }
            }
            if kind != "runs" {
                return;
            }
            // A body that is shorter is left to smaller sizes, unless it is nearly as long.
            for part in own.chunks(size.max(1)).filter(|part| part.len() > size / 2) {
                let (start, end) = (part[0].0, part[part.len() - 1].1);
                runs.push((end - start, format!("remove:{index}:{start}:{end}")));
            }
        };
        let mut each = |number: usize, statement: &mut Statement| {
            if kind == "unwraps" {
                let all = count(&mut vec![statement.clone()]);
                for (which, inner) in bodies_of(statement).into_iter().enumerate() {
                    let gain = all - count(inner);
                    others.push((gain, format!("unwrap:{index}:{number}:{which}")));
                }
            }
            if kind == "links" {
                if let Statement::Call(_, callee, _) = statement
                    && known.callee(callee).is_some()
                {
                    others.push((0, format!("name:{index}:{number}")));
                }
                let mut position = 0;
                each_operand(statement, &mut |operand| {
                    for (which, _) in known.sources(operand) {
                        others.push((0, format!("source:{index}:{number}:{position}:{which}")));
                    }
                    position += 1;
                });
            }
            if kind == "constants" {
                let mut position = 0;
                each_operand(statement, &mut |operand| {
                    if type_of(operand, &known.types).is_some() {
                        let bits = match operand {
                            Operand::Constant(_, bits) => Some(*bits),
                            _ => None,
                        };
                        // Never from 0 to 1, so that this comes to an end.
                        for simple in [0, 1] {
                            if bits.is_none_or(|bits| bits > simple) {
                                let edit = format!("constant:{index}:{number}:{position}:{simple}");
                                others.push((0, edit));
                            }
                        }
                    }
                    position += 1;
                });
            }
        };
        visit(&mut function.body, &mut 0, &mut run, &mut each);
        out.append(&mut runs);
        out.append(&mut others);
    }
    out.sort_by_key(|(gain, _)| std::cmp::Reverse(*gain));
    out
}

// ---- Showing a program

fn show_body(body: &Body, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    let mut nested = |head: String, parts: &[(String, &Body)]| {
        writeln!(out, "{indent}{head}").expect("a string takes any text");
        for (name, body) in parts {
            writeln!(out, "{indent} {name}:").expect("a string takes any text");
            show_body(body, depth + 1, out);
        }
    };
    for statement in body {
        match statement {
            Statement::WithStorage(local, ty, body) => {
                nested(
                    format!("WithStorage({local}, {ty:?})"),
                    &[("in it".into(), body)],
                );
            }
            Statement::WithWitness(table, id, terms, variables, body) => nested(
                format!("WithWitness({table:?}, {id:?}, {terms:?}, {variables:?})"),
                &[("in it".into(), body)],
            ),
            Statement::Block(body) => nested("Block".into(), &[("in it".into(), body)]),
            Statement::Loop(body) => nested("Loop".into(), &[("in it".into(), body)]),
            Statement::Cond(test, on_true, on_false) => nested(
                format!("Cond({test:?})"),
                &[("true".into(), on_true), ("false".into(), on_false)],
            ),
            Statement::Switch(value, arms, otherwise) => {
                let mut parts: Vec<(String, &Body)> = (arms.iter())
                    .map(|arm| (format!("{:?}", arm.keys), &arm.body))
                    .collect();
                parts.push(("otherwise".into(), otherwise));
                nested(format!("Switch({value:?})"), &parts);
            }
            simple => nested(format!("{simple:?}"), &[]),
        }
    }
}

/// Writes a list of the text of things, with those that are there several times in a row only once.
fn listed(all: impl Iterator<Item = String>) -> String {
    let mut runs: Vec<(String, usize)> = Vec::new();
    for text in all {
        match runs.last_mut() {
            Some((last, count)) if *last == text => *count += 1,
            _ => runs.push((text, 1)),
        }
    }
    let run = |(text, count): &(String, usize)| match count {
        1 => text.clone(),
        _ => format!("{count} x {text}"),
    };
    format!("[{}]", runs.iter().map(run).collect::<Vec<_>>().join(", "))
}

fn show(program: &mut Program) -> String {
    let (mut out, mut total) = (String::new(), 0);
    for (id, declaration) in &program.declarations {
        writeln!(out, "{}: {declaration:?}", id.0).expect("a string takes any text");
    }
    for (id, function) in &mut program.functions {
        total += count(&mut function.body);
        let debug = |types: &[Ty]| listed(types.iter().map(|it| format!("{it:?}")));
        let terms = listed(function.generics.terms.iter().map(|it| format!("{it:?}")));
        writeln!(
            out,
            "\n{}: {} generic parameters, terms {terms}\n  parameters {}, result {:?}, variables {}, entry {:?}",
            id.0,
            function.generics.parameter_count,
            debug(&function.parameters),
            function.result,
            debug(&function.variables),
            function.entry
        )
        .expect("a string takes any text");
        show_body(&function.body, 1, &mut out);
    }
    out + &format!("\n{total} statements\n")
}

fn run(arguments: &[String]) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match &words[..] {
        ["show", file] => print!("{}", show(&mut Program::read(Path::new(file))?)),
        [
            "edits",
            file,
            kind @ ("returns" | "unwraps" | "links" | "constants"),
        ] => {
            for (_, edit) in list(&mut Program::read(Path::new(file))?, kind, 0) {
                println!("{edit}");
            }
        }
        ["edits", file, "runs", size] => {
            let size = size.parse().map_err(|_| format!("{size:?} is no size"))?;
            for (_, edit) in list(&mut Program::read(Path::new(file))?, "runs", size) {
                println!("{edit}");
            }
        }
        ["make", file, folder] => {
            let program = Program::read(Path::new(file))?;
            let mut lines = String::new();
            let read = io::stdin().read_to_string(&mut lines);
            read.map_err(|error| error.to_string())?;
            for line in lines.lines() {
                let mut words = line.split(' ');
                let name = words.next().unwrap_or_default();
                let edits: Vec<&str> = words.collect();
                let path = Path::new(folder).join(format!("{name}.mir"));
                fs::write(&path, edited(&program, &edits)?.to_bytes())
                    .map_err(|error| format!("{}: {error}", path.display()))?;
            }
        }
        _ => {
            return Err(
                "usage: shrink show FILE | edits FILE runs SIZE|returns|unwraps|links|constants | make FILE FOLDER"
                    .into(),
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("error: {why}");
            ExitCode::FAILURE
        }
    }
}
