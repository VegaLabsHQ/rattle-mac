//! Splits a translated program into modules, which are what is compiled, and compiled again after an edit.
//!
//! An item is in a module of its own crate, which the hash in its symbol chooses. So an edit changes the
//! module of the function that was edited, and those that use anything of it which changed with it.

use crate::debug::{Metadata, Origin};
use crate::sha256;
use crate::shared::{Threads, for_each};
use crate::target::Target;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::ops::Range;

/// A file of LLVM's textual IR.
pub struct Module {
    /// The crate, and the module's number there. No other module of the program has the same.
    pub name: String,
    /// The SHA-256 of the text. Modules with the same one are the same.
    pub key: String,
    pub text: String,
}

/// Which modules have an item.
pub(crate) enum Placing {
    /// One module of the crate with this number has it. This hash chooses the module.
    Once { home: usize, hash: u64 },
    /// Each module that uses it has a copy, which other modules can't see or take for their own.
    WhereUsed,
}

/// Something that was translated.
pub(crate) struct Record {
    symbol: String,
    placing: Placing,
    /// How a module that uses it declares it.
    declaration: String,
    text: String,
    /// Where the text names each global that it uses, once for each.
    uses: Vec<Range<usize>>,
    /// How those of them are declared that the program doesn't have.
    outside: BTreeMap<String, String>,
    /// Where it is in the source, if it is a function that says so. The text has numbers that count from this.
    pub(crate) origin: Option<Origin>,
    pub(crate) leads: Leads,
}

/// What a program gets to from something of it.
#[derive(Default)]
pub(crate) struct Leads {
    /// Whether the program starts with it, or C calls it.
    pub(crate) is_start: bool,
    /// Why the program is refused if it gets here.
    doubts: Vec<String>,
    /// The globals that it uses in code that isn't only for one of several tables, if it has such code. The program may never
    /// get to the others.
    certain: Option<HashSet<String>>,
}

impl Leads {
    /// Those of a function with this body, which has code for one of several tables in these places.
    pub(crate) fn of(body: &str, arms: &[Range<usize>], doubts: Vec<String>) -> Self {
        let starts = [0].into_iter().chain(arms.iter().map(|arm| arm.end));
        let ends = arms.iter().map(|arm| arm.start).chain([body.len()]);
        let globals = |(start, end): (usize, usize)| {
            let part = &body[start..end];
            symbols_in(part).into_iter().map(|at| part[at].to_string())
        };
        Leads {
            is_start: false,
            doubts,
            certain: (!arms.is_empty()).then(|| starts.zip(ends).flat_map(globals).collect()),
        }
    }
}

/// Why a program that has all of this is refused for what it gets to. A function can be there only because code for one of
/// several tables uses it, and that code may be for a table that never gets there.
pub(crate) fn doubts_in(records: &[Record]) -> BTreeSet<String> {
    let mut doubts = BTreeSet::new();
    if records.iter().all(|it| it.leads.doubts.is_empty()) {
        return doubts;
    }
    let by_symbol: HashMap<&str, &Record> =
        records.iter().map(|it| (it.symbol.as_str(), it)).collect();
    let mut next: Vec<&Record> = records.iter().filter(|it| it.leads.is_start).collect();
    let mut seen: HashSet<&str> = next.iter().map(|it| it.symbol.as_str()).collect();
    while let Some(record) = next.pop() {
        doubts.extend(record.leads.doubts.iter().cloned());
        let certain = record.leads.certain.as_ref();
        let uses = record.uses();
        for symbol in uses.filter(|it| certain.is_none_or(|certain| certain.contains(*it))) {
            if let Some(used) = by_symbol.get(symbol)
                && seen.insert(symbol)
            {
                next.push(used);
            }
        }
    }
    doubts
}

impl Record {
    /// What is declared here may be more than it uses.
    pub(crate) fn new(
        symbol: String,
        placing: Placing,
        declaration: String,
        text: String,
        declared: &BTreeMap<String, String>,
    ) -> Self {
        let uses = symbols_in(&text);
        let line_of = |at: &Range<usize>| {
            let (symbol, line) = declared.get_key_value(&text[at.clone()])?;
            Some((symbol.clone(), line.clone()))
        };
        Record {
            outside: uses.iter().filter_map(line_of).collect(),
            symbol,
            placing,
            declaration,
            text,
            uses,
            origin: None,
            leads: Leads::default(),
        }
    }

    fn uses(&self) -> impl Iterator<Item = &str> {
        self.uses.iter().map(|at| &self.text[at.clone()])
    }
}

/// Where some text names each global, once for each, in the order of their names.
fn symbols_in(text: &str) -> Vec<Range<usize>> {
    let (bytes, mut found, mut at) = (text.as_bytes(), Vec::new(), 0);
    while let Some(next) = text[at..].find('@') {
        let start = at + next;
        let is_plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"._$".contains(byte);
        let own = &bytes[start + 1..];
        let length = if own.first() == Some(&b'"') {
            own[1..]
                .iter()
                .position(|byte| *byte == b'"')
                .map_or(own.len(), |end| end + 2)
        } else {
            own.iter()
                .position(|byte| !is_plain(byte))
                .unwrap_or(own.len())
        };
        at = start + 1 + length;
        found.push(start..at);
    }
    found.sort_unstable_by_key(|at| &bytes[at.clone()]);
    found.dedup_by_key(|at| &bytes[at.clone()]);
    found
}

/// The most functions per module, on average over a crate. The fewest are half as many.
const MOST_FUNCTIONS: usize = 96;

/// How many modules a crate with this many functions has. It is a power of two, so that it stays the same
/// while few functions come and go. If it doubles, half of the functions stay where they are.
fn module_count(functions: usize) -> usize {
    functions.div_ceil(MOST_FUNCTIONS).next_power_of_two()
}

/// Whether the name of a crate or a program can be part of a file's name.
pub(crate) fn is_file_name(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
    !name.is_empty() && name.bytes().all(is_plain)
}

/// What a module is made of.
struct Plan<'a> {
    name: String,
    /// The name of its crate.
    home: &'a str,
    /// What only this module has.
    own: Vec<usize>,
}

/// A whole program, and how it is split.
pub(crate) struct Split<'a> {
    records: Vec<Record>,
    /// For each record, those that it uses.
    uses: Vec<Vec<usize>>,
    plans: Vec<Plan<'a>>,
}

impl<'a> Split<'a> {
    /// Splits all that a program has, whose crates have these names. It fails if something is used that
    /// nothing has, or if no file can be named after a crate.
    pub(crate) fn new(
        records: Vec<Record>,
        crates: &[&'a str],
        threads: Threads,
    ) -> io::Result<Result<Self, Vec<String>>> {
        let mut problems = Vec::new();
        let mut by_symbol = HashMap::with_capacity(records.len());
        for (number, record) in records.iter().enumerate() {
            let other = by_symbol.insert(record.symbol.as_str(), number);
            assert!(
                other.is_none_or(|other| is_same_copy(&records[other], record)),
                "two items with one hash are refused before this"
            );
        }
        let find = |number: usize| {
            let (record, mut found, mut missing) = (&records[number], Vec::new(), Vec::new());
            for symbol in record.uses().filter(|symbol| *symbol != record.symbol) {
                match by_symbol.get(symbol) {
                    Some(used) => found.push(*used),
                    None if record.outside.contains_key(symbol) => {}
                    None => missing.push(format!(
                        "in `{}`: it uses `{symbol}`, but nothing has it",
                        record.symbol
                    )),
                }
            }
            (found, missing)
        };
        let (uses, missing): (Vec<_>, Vec<_>) =
            for_each(threads, records.len(), find)?.into_iter().unzip();
        problems.extend(missing.into_iter().flatten());

        let mut homes: Vec<Vec<(u64, usize)>> = vec![Vec::new(); crates.len()];
        for (number, record) in records.iter().enumerate() {
            if let Placing::Once { home, hash } = record.placing {
                homes[home].push((hash, number));
            }
        }
        let (mut plans, mut names) = (Vec::new(), HashSet::new());
        for (own, name) in homes.into_iter().zip(crates) {
            if own.is_empty() {
                continue;
            }
            // Most disks of a Mac take two names for one if only their case differs.
            if !is_file_name(name) || !names.insert(name.to_ascii_lowercase()) {
                problems.push(format!("no file can be named after the crate `{name}`"));
            }
            let is_function = |it: &&(u64, usize)| records[it.1].text.starts_with("define ");
            let count = module_count(own.iter().filter(is_function).count());
            let mut modules = vec![Vec::new(); count];
            for (hash, number) in own {
                modules[(hash % count as u64) as usize].push(number);
            }
            let named = |(number, own): (usize, Vec<usize>)| Plan {
                name: format!("{name}.{number:03}"),
                home: name,
                own,
            };
            let is_used = |plan: &Plan| !plan.own.is_empty();
            plans.extend(modules.into_iter().enumerate().map(named).filter(is_used));
        }
        if !problems.is_empty() {
            problems.sort();
            return Ok(Err(problems));
        }
        Ok(Ok(Split {
            records,
            uses,
            plans,
        }))
    }

    /// How many modules there are.
    pub(crate) fn count(&self) -> usize {
        self.plans.len()
    }

    /// Writes a module. All that is in it is in the order of its symbols.
    pub(crate) fn print(&self, number: usize, target: &Target) -> Module {
        let plan = &self.plans[number];
        let mut own: Vec<usize> = plan.own.clone();
        let mut known: HashSet<usize> = own.iter().copied().collect();
        let mut declared: BTreeMap<&str, &str> = BTreeMap::new();
        let mut done = 0;
        while let Some(number) = own.get(done).copied() {
            done += 1;
            for (symbol, line) in &self.records[number].outside {
                // Calls of one function of the runtime may give it more arguments or fewer. LLVM takes any of
                // them for its declaration, but which one it is must not depend on the order here.
                let line = line.as_str();
                let other = declared.entry(symbol).or_insert(line);
                *other = line.min(other);
            }
            for used in &self.uses[number] {
                let record = &self.records[*used];
                match record.placing {
                    Placing::WhereUsed => {
                        if known.insert(*used) {
                            own.push(*used);
                        }
                    }
                    Placing::Once { .. } => {
                        if !known.contains(used) {
                            declared.insert(&record.symbol, &record.declaration);
                        }
                    }
                }
            }
        }
        own.sort_unstable_by_key(|number| &self.records[*number].symbol);

        let head = format!("target triple = \"{}\"\n\n", target.triple);
        let own = || own.iter().map(|number| &self.records[*number]);
        let lines = || declared.values().flat_map(|line| [*line, "\n"]);
        let all = || [head.as_str()].into_iter().chain(lines()).chain(["\n"]);
        let texts = own().map(|record| record.text.as_str());
        let mut text = String::with_capacity(all().chain(texts).map(str::len).sum());
        text.extend(all());
        let mut metadata = Metadata::new(plan.home);
        for record in own() {
            metadata.define(&record.text, record.origin.as_ref(), &mut text);
        }
        metadata.finish(&mut text);
        Module {
            name: plan.name.clone(),
            key: sha256::hex(text.as_bytes()),
            text,
        }
    }
}

/// Whether these are one size and alignment, which is written with each table that points to it.
fn is_same_copy(a: &Record, b: &Record) -> bool {
    matches!(a.placing, Placing::WhereUsed) && a.text == b.text
}
