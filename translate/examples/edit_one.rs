//! Changes one constant in a crate of the reference pack, and says which modules of the compiler that changes.
//!
//! `edit_one PACK [CRATE...]` does this for a plain function, for an inline one and for a generic one, in each of
//! these crates or in all. The modules that change have to be those that have the function, which for a plain
//! one is a single module. It ends with 1 if that isn't so, if no change of a crate's constants shows, or if one of
//! the three kinds was in none of the crates.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::{env, fs, thread};
use translate::file::checksum;
use translate::mir::{Function, Pack, Reader, Result};
use translate::{Sources, Variadics};

/// The crate that has the compiler's `main`.
const START: &str = "rattle";

/// How many constants of a crate are tried. One may be in code that nothing reaches, and then changes nothing.
const MOST_TRIED: usize = 40;

/// What is kept of the modules of a translation.
#[derive(Default)]
struct Translated {
    keys: BTreeMap<String, String>,
    /// The modules that define each function, by its path.
    homes: HashMap<String, BTreeSet<String>>,
}

fn translate(paths: &[PathBuf]) -> std::result::Result<Translated, Vec<String>> {
    let threads = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let all = Mutex::new(Translated::default());
    let sources = Sources {
        target: &translate::target::AARCH64_MACOS,
        crate_name: START,
        is_library: false,
        paths,
        variadics: &Variadics::new(),
        has_debug_info: true,
        sanitizer: None,
        keeps_frames: false,
    };
    translate::translate(sources, threads, |module| {
        let is_definition = |line: &&str| line.starts_with("define ") && line.contains("@\"");
        // After the quote come a hash of 16 digits and a dot.
        let path = |line: &str| Some(line.split('"').nth(1)?.get(17..)?.to_string());
        let own: BTreeSet<String> = module
            .text
            .lines()
            .filter(is_definition)
            .filter_map(path)
            .collect();
        let mut all = all.lock().expect("no other thread panics");
        for path in own {
            all.homes
                .entry(path)
                .or_default()
                .insert(module.name.clone());
        }
        all.keys.insert(module.name, module.key);
        Ok(())
    })?;
    Ok(all.into_inner().expect("no thread panicked"))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// There is one of it, in one module.
    Plain,
    /// Each module that uses it has a copy, or several if it is generic too.
    Inline,
    /// There is one for each list of arguments, each in one module.
    Generic,
}

const KINDS: [Kind; 3] = [Kind::Plain, Kind::Inline, Kind::Generic];

/// A function of a file that can be edited.
struct Candidate {
    path: String,
    kind: Kind,
    /// Where in the file the lowest byte of each of its constants is.
    constants: Vec<usize>,
}

/// A crate's file, and what is needed to change it.
struct Editable {
    bytes: Vec<u8>,
    /// Where the items are. Their checksum follows.
    items: (usize, usize),
    candidates: Vec<Candidate>,
}

const CHECKSUM_BYTES: usize = 8;

/// The two lengths at the end of a file, each with a checksum.
const FOOTER_BYTES: usize = 2 * (4 + CHECKSUM_BYTES);

fn text(r: &mut Reader) -> Result<String> {
    let count = u32::read(r)?;
    r.part(count as usize)?.text()
}

/// Finds the functions of a file that [`translate::file::read`] accepts.
fn editable(bytes: Vec<u8>) -> Result<Editable> {
    let mut r = Reader::new(&bytes);
    let line = bytes.iter().position(|byte| *byte == b'\n').unwrap_or(0);
    r.take(line + 1)?;
    let versions = r.fixed_u64()?;
    r.take(versions as usize)?;
    r.take(4 + CHECKSUM_BYTES)?;
    let start = bytes.len() - r.rest().len();
    let mut footer = Reader::new(&bytes[bytes.len() - CHECKSUM_BYTES - 4..]);
    let with_pages = footer.fixed_u32()? as usize;
    let end = bytes.len() - FOOTER_BYTES - with_pages - CHECKSUM_BYTES;

    let mut candidates = Vec::new();
    let mut r = Reader::new(&bytes[..end]);
    r.take(start)?;
    for _ in 0..u32::read(&mut r)? {
        r.take(8)?;
        let path = text(&mut r)?;
        if bool::read(&mut r)? {
            r.counted()?;
        }
        if !bool::read(&mut r)? {
            continue;
        }
        let mut own = r.counted()?;
        let code = own.rest();
        let at = end - r.rest().len() - code.len();
        let is_generic = Function::read(&mut own)?.generics.parameter_count > 0;
        let is_inline = bool::read(&mut r)?;
        r.take(2)?;
        if bool::read(&mut r)? {
            r.fixed_u32()?;
        }
        r.fixed_u32()?;
        r.counted()?;
        candidates.push(Candidate {
            path,
            kind: match (is_inline, is_generic) {
                (true, _) => Kind::Inline,
                (false, true) => Kind::Generic,
                (false, false) => Kind::Plain,
            },
            constants: constants(code)?.into_iter().map(|it| at + it).collect(),
        });
    }
    Ok(Editable {
        items: (start, end),
        candidates,
        bytes,
    })
}

/// How many bytes of `Operand::Constant` come before its number, if these bytes are one whose type is `bool` or
/// an integer.
fn bytes_before_number(bytes: &[u8]) -> Option<usize> {
    match bytes {
        // `Bool`, `Usize` and `Isize`, by their positions in `Ty`. `Int` has the integer after it.
        [1, 1..=3, ..] => Some(2),
        [1, 6, 0..=9, ..] => Some(3),
        _ => None,
    }
}

/// Where in a function's code the lowest byte of each constant is, for as many as are tried.
fn constants(code: &[u8]) -> Result<Vec<usize>> {
    let print = |code: &[u8]| Ok(format!("{:?}", Function::read(&mut Reader::new(code))?));
    let mut found = Vec::new();
    let mut before = None;
    for start in 0..code.len() {
        let Some(own) = bytes_before_number(&code[start..]) else {
            continue;
        };
        let at = start + own;
        if at + size_of::<u64>() > code.len() || found.len() == MOST_TRIED {
            continue;
        }
        let mut changed = code.to_vec();
        changed[at] ^= 1;
        let before: &String = match &before {
            Some(before) => before,
            None => before.insert(print(code)?),
        };
        // These bytes may also be something else, and then not only a constant changes, or it can't be read.
        let is_constant = print(&changed).is_ok_and(|after| is_one_constant(before, &after));
        if is_constant {
            found.push(at);
        }
    }
    Ok(found)
}

/// Whether two functions that are printed like this differ in the number of one constant, and in nothing else.
fn is_one_constant(before: &str, after: &str) -> bool {
    // The type of the constant that a part starts with, and what follows its number: `Int(U64), 5)` and more.
    // What comes before the first constant is no such part.
    let around = |(position, part): (usize, &str)| {
        let (ty, rest) = part.split_once(", ").filter(|_| position > 0)?;
        let (number, rest) = rest.split_once(')')?;
        number.parse::<u64>().ok()?;
        Some((ty.to_string(), rest.to_string()))
    };
    let parts = |text: &str| -> Vec<String> { text.split("Constant(").map(Into::into).collect() };
    let (before, after) = (parts(before), parts(after));
    let differ: Vec<usize> = (0..before.len().max(after.len()))
        .filter(|position| before.get(*position) != after.get(*position))
        .collect();
    let [position] = differ[..] else {
        return false;
    };
    let (Some(a), Some(b)) = (before.get(position), after.get(position)) else {
        return false;
    };
    around((position, a)).is_some() && around((position, a)) == around((position, b))
}

impl Editable {
    /// The file with one bit of this byte changed, and the checksum that then is right.
    fn with_change(&self, at: usize) -> Vec<u8> {
        let mut bytes = self.bytes.clone();
        bytes[at] ^= 1;
        let (start, end) = self.items;
        let sum = checksum(&bytes[start..end]);
        bytes[end..end + CHECKSUM_BYTES].copy_from_slice(&sum.to_le_bytes());
        bytes
    }
}

/// What came of editing a function of some kind in a crate.
#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    /// The modules changed that should.
    Right,
    /// Others did, or none did.
    Wrong,
    /// The program has no such function with a constant.
    None,
}

/// Edits a function of this kind in a crate.
fn edit(
    own: &Editable,
    kind: Kind,
    before: &Translated,
    paths: &[PathBuf],
    number: usize,
    scratch: &Path,
) -> std::result::Result<Outcome, String> {
    let name = paths[number].file_stem().unwrap_or_default().display();
    let of_kind = || own.candidates.iter().filter(|it| it.kind == kind);
    let tries = of_kind().filter_map(|it| Some((it, before.homes.get(&it.path)?)));
    let mut tries =
        tries.flat_map(|(it, homes)| it.constants.iter().map(move |at| (it, homes, *at)));
    let mut tried = 0;
    for (candidate, homes, at) in tries.by_ref().take(MOST_TRIED) {
        tried += 1;
        let edited = scratch.join(format!("{name}.bodies"));
        fs::write(&edited, own.with_change(at)).map_err(|error| error.to_string())?;
        let mut paths = paths.to_vec();
        paths[number] = edited;
        let after = translate(&paths).map_err(|problems| problems.join("\n"))?;
        let mut changed = BTreeSet::new();
        for (name, key) in &before.keys {
            if after.keys.get(name) != Some(key) {
                changed.insert(name.clone());
            }
        }
        if changed.is_empty() {
            continue;
        }
        let is_right = changed == *homes
            && after.keys.len() == before.keys.len()
            && (kind != Kind::Plain || changed.len() == 1);
        let verdict = if is_right { "ok" } else { "WRONG" };
        let list: Vec<&str> = changed.iter().take(6).map(String::as_str).collect();
        let more = if changed.len() > list.len() {
            " .."
        } else {
            ""
        };
        println!(
            "{verdict} {name} {kind:?}: {} of {} modules, {}{more} by `{}`",
            changed.len(),
            before.keys.len(),
            list.join(" "),
            candidate.path
        );
        return Ok(if is_right {
            Outcome::Right
        } else {
            Outcome::Wrong
        });
    }
    let in_program = of_kind().filter(|it| before.homes.contains_key(&it.path));
    let (verdict, outcome) = if tried == 0 {
        ("none", Outcome::None)
    } else {
        ("WRONG", Outcome::Wrong)
    };
    println!(
        "{verdict} {name} {kind:?}: the program has {} such functions, {tried} constants tried",
        in_program.count()
    );
    Ok(outcome)
}

fn run(pack: &Path, wanted: &[String]) -> std::result::Result<bool, String> {
    let folder = pack.join("stage5");
    let entries =
        fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().is_some_and(|it| it == "bodies") {
            paths.push(path);
        }
    }
    paths.sort();
    let scratch = env::temp_dir().join(format!("edit_one-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
    let before = translate(&paths).map_err(|problems| problems.join("\n"))?;
    let mut outcomes = Vec::new();
    for (number, path) in paths.iter().enumerate() {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if !wanted.is_empty() && !wanted.iter().any(|it| *it == name) {
            continue;
        }
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let own = editable(bytes).map_err(|bad| format!("{name}: {}, at {}", bad.0, bad.1))?;
        for kind in KINDS {
            outcomes.push((kind, edit(&own, kind, &before, &paths, number, &scratch)?));
        }
    }
    fs::remove_dir_all(&scratch).map_err(|error| error.to_string())?;
    let mut is_right = true;
    for kind in KINDS {
        let count = |wanted: Outcome| outcomes.iter().filter(|it| **it == (kind, wanted)).count();
        let (right, wrong) = (count(Outcome::Right), count(Outcome::Wrong));
        println!(
            "{kind:?}: {right} crates right, {wrong} wrong, {} have none",
            count(Outcome::None)
        );
        is_right &= wrong == 0 && right > 0;
    }
    Ok(is_right)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let Some((pack, wanted)) = arguments.split_first() else {
        eprintln!("usage: edit_one PACK [CRATE...]");
        return ExitCode::from(2);
    };
    match run(Path::new(pack), wanted) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(problem) => {
            eprintln!("error: {problem}");
            ExitCode::FAILURE
        }
    }
}
