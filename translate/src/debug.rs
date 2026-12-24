//! Where in the source the functions and their instructions come from, for crash reports, debuggers and profilers.
//!
//! MIR has no positions of its own. But a crate whose root is in the dialect of Rust has the messages of its panics
//! say where they come from, so there MIR has the position of each operator that can fail, and of each call of a
//! function with `#[track_caller]`. `compiler/elaborate/src/emit/location.rt` writes them. An instruction with none is
//! of the line 0, by which DWARF says that no line is known. It must not seem to be of the line before it.

use crate::file::Defined;
use crate::mir::{Body, Constant, Constants, FunctionRef, IntTy, ItemId, Local, Operand};
use crate::mir::{Rvalue, Statement, Static, Ty};
use crate::types::{Program, Shared};
use std::collections::{BTreeMap, HashMap};
use std::fmt::{Display, Write};
use std::mem::replace;
use std::ops::Range;

/// The end of the name of each static that has the path of a file. The rest is the path of the module that is in the
/// file. This is `FILE` in `compiler/driver/src/passes/locations.rt`.
const FILE: &str = "::file-path-0";

/// The path of the function that a checked operator calls when it fails.
const FAILED_OPERATOR: [&str; 3] = ["core", "panicking", "failed_operator_at"];

/// The variant of `core::panicking::Location` that has a file and a number.
const AT: u32 = 1;

/// The folder that the paths of files are from, which is that of the program's manifest. The place where that is must
/// change no module.
const FOLDER: &str = ".";

/// The largest column that LLVM can hold.
const MAX_COLUMN: u64 = u16::MAX as u64;

/// Stands before the number of a position in the text of a function. The numbers there count from the function's own,
/// and only a module knows which others come before them. No other text has this character.
const MARK: char = '\u{1}';

/// The number of a function itself among its positions.
const OWN: usize = 0;

/// The number of the position of what has none.
const NOWHERE: usize = 1;

/// The paths of a program's source files, as far as MIR has them.
pub(crate) struct Files<'a> {
    /// By the static that has the path
    by_static: HashMap<ItemId, Shared<str>>,
    /// By the path of the module that is in the file
    by_module: HashMap<&'a str, Shared<str>>,
}

impl<'a> Files<'a> {
    /// Reads them from the statics of a program, each of which is given with its name.
    pub(crate) fn new(
        statics: impl Iterator<Item = (&'a str, &'a Static)>,
    ) -> Result<Self, Vec<String>> {
        let (mut by_static, mut by_module) = (HashMap::new(), HashMap::new());
        let mut problems = Vec::new();
        for (name, found) in statics {
            let Some(module) = name.strip_suffix(FILE) else {
                continue;
            };
            match path_in(&found.initial) {
                Some(path) => {
                    let path: Shared<str> = path.into();
                    by_static.insert(found.id, path.clone());
                    by_module.insert(module, path);
                }
                None => problems.push(format!("in `{name}`: this isn't the path of a file")),
            }
        }
        if problems.is_empty() {
            Ok(Files {
                by_static,
                by_module,
            })
        } else {
            problems.sort();
            Err(problems)
        }
    }

    /// The file of the innermost module that has the item with this path.
    fn of_item(&self, path: &str) -> Option<&Shared<str>> {
        let mut ends = path.rmatch_indices("::").map(|(end, _)| end);
        ends.find_map(|end| self.by_module.get(&path[..end]))
    }
}

/// The path in a static, whose first byte is its length. It is an array of words, the lowest byte of each first.
fn path_in(constant: &Constant) -> Option<String> {
    let Constant::Aggregate(_, 0, Constants::Each(words)) = constant else {
        return None;
    };
    let mut bytes = Vec::new();
    for word in words {
        let Constant::Scalar(Ty::Int(IntTy::U64), bits) = word else {
            return None;
        };
        bytes.extend(u64::try_from(*bits).ok()?.to_le_bytes());
    }
    let (length, rest) = bytes.split_first()?;
    let path = rest.get(..usize::from(*length))?;
    String::from_utf8(path.to_vec()).ok()
}

/// A line and a column, which count from 1. The column 0 is none.
type Place = (u32, u32);

/// The position that this number stands for, whose high half has the line and whose low half the column. There both
/// count from 0.
fn place_of(number: u64) -> Option<Place> {
    let (line, column) = ((number >> 32) + 1, (number & u64::from(u32::MAX)) + 1);
    let column = if column > MAX_COLUMN { 0 } else { column };
    Some((u32::try_from(line).ok()?, column as u32))
}

/// What is known of a local's value before the program runs.
#[derive(Clone, Copy)]
enum Fact {
    /// No statement so far gives it a value.
    Unset,
    /// It is the address of the static that has the path of a file.
    File(ItemId),
    /// It is a location, with the local that has its file, and its number.
    Location(Local, u64),
    Unknown,
}

impl Fact {
    fn of(value: Option<&Rvalue>) -> Self {
        match value {
            Some(Rvalue::StaticPointer(id)) => Fact::File(*id),
            Some(Rvalue::Construct(_, AT, fields)) => match fields[..] {
                [Operand::Copy(file), Operand::Constant(_, number)] => Fact::Location(file, number),
                _ => Fact::Unknown,
            },
            _ => Fact::Unknown,
        }
    }
}

/// A function in the source, and the positions there of its instructions.
pub(crate) struct Origin {
    /// The function's path
    name: String,
    file: Shared<str>,
    /// The positions whose numbers are in the text, from the one after [`NOWHERE`] on
    places: Vec<Place>,
}

impl Origin {
    /// That of a function of this program, if any is wanted.
    fn new(program: &Program, found: &Defined) -> Option<Self> {
        let files = program.files.as_ref()?;
        let file = files.of_item(&found.name).cloned();
        Some(Origin {
            name: found.name.clone(),
            file: file.unwrap_or_else(|| program.crates[program.homes[&found.id]].into()),
            places: Vec::new(),
        })
    }
}

/// The positions of a function that is being translated.
pub(crate) struct Position<'a> {
    /// The files that a position can be in, if the function's crate has positions
    files: Option<&'a Files<'a>>,
    origin: Option<Origin>,
    /// The number of each of the origin's places
    numbers: HashMap<Place, usize>,
    facts: Vec<Fact>,
    /// The number of the position of what is written now
    now: usize,
}

impl<'a> Position<'a> {
    pub(crate) fn new(program: &'a Program<'a>, found: &Defined) -> Self {
        let files = program.files.as_ref();
        Position {
            files: files.filter(|files| files.of_item(&found.name).is_some()),
            origin: Origin::new(program, found),
            numbers: HashMap::new(),
            facts: Vec::new(),
            now: NOWHERE,
        }
    }

    // ---- What locals are

    /// Notes a statement that gives a local this value, or one that isn't known. It only counts for one of these locals,
    /// since the others may be of another scope. If there are two for one local, either may be the last to have run.
    pub(crate) fn note(&mut self, own: Range<usize>, local: Local, value: Option<&Rvalue>) {
        let local = local as usize;
        if self.files.is_none() || !own.contains(&local) {
            return;
        }
        if self.facts.len() < own.end {
            self.facts.resize(own.end, Fact::Unset);
        }
        self.facts[local] = match self.facts[local] {
            Fact::Unset => Fact::of(value),
            _ => Fact::Unknown,
        };
    }

    /// Forgets the locals from this one on, whose numbers others get.
    pub(crate) fn forget_from(&mut self, local: usize) {
        self.facts.truncate(local);
    }

    fn fact(&self, local: Local) -> Fact {
        let found = self.facts.get(local as usize);
        found.copied().unwrap_or(Fact::Unset)
    }

    // ---- Where statements are

    /// Goes to the position of a statement in a body, and gives the number of the one before.
    pub(crate) fn enter(&mut self, body: &Body, index: usize) -> usize {
        let next = self.find(body, index);
        let next = next.and_then(|(file, place)| self.number(file, place));
        replace(&mut self.now, next.unwrap_or(NOWHERE))
    }

    /// Goes back to where it was before.
    pub(crate) fn leave(&mut self, before: usize) {
        self.now = before;
    }

    /// The file and position of a statement. A check has those of the failure that it leads to.
    fn find(&self, body: &Body, index: usize) -> Option<(ItemId, Place)> {
        self.files?;
        match &body[index] {
            Statement::Call(_, callee, operands) => {
                let failed = self.of_failed_operator(callee, operands);
                failed.or_else(|| self.of_last(operands))
            }
            Statement::Cond(_, on_true, _) => self.of_failure(on_true),
            Statement::Assign(local, _) => match body.get(index + 1)? {
                Statement::Cond(Operand::Copy(test), on_true, _) if test == local => {
                    self.of_failure(on_true)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// That of the failure of an operator, if this is all that the body does.
    fn of_failure(&self, body: &Body) -> Option<(ItemId, Place)> {
        match &body[..] {
            [Statement::Call(_, callee, operands), Statement::Unreachable] => {
                self.of_failed_operator(callee, operands)
            }
            _ => None,
        }
    }

    fn of_failed_operator(
        &self,
        callee: &FunctionRef,
        operands: &[Operand],
    ) -> Option<(ItemId, Place)> {
        let FunctionRef::Function(id, _) = callee else {
            return None;
        };
        match operands {
            [_, Operand::Copy(file), Operand::Constant(_, number)] if *id == failed_operator() => {
                self.at(*file, *number)
            }
            _ => None,
        }
    }

    /// A function that takes a location takes it last.
    fn of_last(&self, operands: &[Operand]) -> Option<(ItemId, Place)> {
        let Some(Operand::Copy(last)) = operands.last() else {
            return None;
        };
        match self.fact(*last) {
            Fact::Location(file, number) => self.at(file, number),
            _ => None,
        }
    }

    fn at(&self, file: Local, number: u64) -> Option<(ItemId, Place)> {
        match self.fact(file) {
            Fact::File(id) => Some((id, place_of(number)?)),
            _ => None,
        }
    }

    /// The number of a position in this function. MIR has all positions of a function in one file, and says which it is.
    /// The function's path only tells where there are none.
    fn number(&mut self, file: ItemId, place: Place) -> Option<usize> {
        let path = self.files?.by_static.get(&file)?;
        let origin = self.origin.as_mut()?;
        if origin.places.is_empty() {
            origin.file = path.clone();
        } else if origin.file != *path {
            return None;
        }
        let number = self.numbers.entry(place).or_insert_with(|| {
            origin.places.push(place);
            NOWHERE + origin.places.len()
        });
        Some(*number)
    }

    // ---- Writing

    /// Writes one instruction. All of a function's go through here, so that each says where it is from.
    pub(crate) fn write(&self, out: &mut String, instruction: impl Display) {
        let written = match self.origin {
            Some(_) => writeln!(out, "  {instruction}, !dbg {MARK}{}", self.now),
            None => writeln!(out, "  {instruction}"),
        };
        written.expect("a string takes any text");
    }

    pub(crate) fn into_origin(self) -> Option<Origin> {
        self.origin
    }
}

/// What follows the attributes of a function that has an origin.
pub(crate) fn own_mark(origin: Option<&Origin>) -> String {
    origin.map_or_else(String::new, |_| format!(" !dbg {MARK}{OWN}"))
}

/// The id of [`FAILED_OPERATOR`].
fn failed_operator() -> ItemId {
    let [name, path @ ..] = FAILED_OPERATOR;
    path.into_iter().fold(ItemId::root(name), ItemId::child)
}

/// The nodes of LLVM's metadata that tell of a module's functions. Those of them all come first, by these numbers.
const UNIT: usize = 0;
const SIGNATURE: usize = 1;
const FIRST: usize = 5;

/// What a module says of where its functions are from.
pub(crate) struct Metadata<'a> {
    /// The name of the crate that the module is of
    name: &'a str,
    /// The number of the node of each file
    files: BTreeMap<&'a str, usize>,
    nodes: String,
    count: usize,
}

impl<'a> Metadata<'a> {
    pub(crate) fn new(name: &'a str) -> Self {
        Metadata {
            name,
            files: BTreeMap::new(),
            nodes: String::new(),
            count: FIRST,
        }
    }

    fn add(&mut self, node: impl Display) -> usize {
        self.count += 1;
        let number = self.count - 1;
        writeln!(self.nodes, "!{number} = {node}").expect("a string takes any text");
        number
    }

    fn file(&mut self, path: &'a str) -> usize {
        if let Some(number) = self.files.get(path) {
            return *number;
        }
        let number = self.add(file(path));
        self.files.insert(path, number);
        number
    }

    /// Adds a function to the module, whose text goes to `out` with the numbers that its positions have here.
    pub(crate) fn define(&mut self, text: &str, origin: Option<&'a Origin>, out: &mut String) {
        let Some(origin) = origin else {
            return out.push_str(text);
        };
        let file = self.file(&origin.file);
        // MIR doesn't have the line of the function itself. No line before the first that is known can be right.
        let line = origin.places.iter().map(|place| place.0).min().unwrap_or(0);
        let own = self.add(format_args!(
            "distinct !DISubprogram(name: {}, scope: !{file}, file: !{file}, line: {line}, type: !{SIGNATURE}, \
             scopeLine: {line}, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !{UNIT})",
            quoted(&origin.name)
        ));
        self.add(format_args!("!DILocation(line: 0, scope: !{own})"));
        for (line, column) in &origin.places {
            self.add(format_args!(
                "!DILocation(line: {line}, column: {column}, scope: !{own})"
            ));
        }
        let mut parts = text.split(MARK);
        out.extend(parts.next());
        for part in parts {
            let end = part.find(|c: char| !c.is_ascii_digit());
            let (number, rest) = part.split_at(end.unwrap_or(part.len()));
            let number: usize = number.parse().expect("a number follows each mark");
            write!(out, "!{}{rest}", own + number).expect("a string takes any text");
        }
    }

    /// Ends the module. It says nothing if no function has an origin.
    pub(crate) fn finish(self, out: &mut String) {
        if self.nodes.is_empty() {
            return;
        }
        let file = file(self.name);
        write!(
            out,
            "!llvm.dbg.cu = !{{!{UNIT}}}\n\
             !llvm.module.flags = !{{!3, !4}}\n\
             !{UNIT} = distinct !DICompileUnit(language: DW_LANG_Rust, file: !2, producer: \"translate\", \
             isOptimized: true, runtimeVersion: 0, emissionKind: LineTablesOnly)\n\
             !{SIGNATURE} = !DISubroutineType(types: !{{null}})\n\
             !2 = {file}\n\
             !3 = !{{i32 2, !\"Debug Info Version\", i32 3}}\n\
             !4 = !{{i32 7, !\"Dwarf Version\", i32 5}}\n\
             {}",
            self.nodes
        )
        .expect("a string takes any text");
    }
}

/// The node of a file.
fn file(path: &str) -> String {
    let (path, folder) = (quoted(path), quoted(FOLDER));
    format!("!DIFile(filename: {path}, directory: {folder})")
}

/// Some text as LLVM's metadata has it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for byte in text.bytes() {
        if (b' '..=b'~').contains(&byte) && !b"\"\\".contains(&byte) {
            out.push(char::from(byte));
        } else {
            write!(out, "\\{byte:02X}").expect("a string takes any text");
        }
    }
    out + "\""
}
