//! Programs that check their own accesses of memory while they run, and what they say of a wrong one.
//!
//! LLVM adds the checks to every function, and a library that comes with clang makes them. It has to see all that happens to
//! memory, so the runtime is compiled with the checks too, and the blocks of the heap come from C's `malloc`.

use crate::compile::{Failure, FrontEnd};
use crate::files::cannot;
use crate::foreign::write_parts;
use crate::manifest::{Crate, STANDARD_LIBRARY, Target};
use crate::process;
use crate::store::Run;
use crate::toolchain::Toolchain;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::mem;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use translate::Sanitizer;

/// The option of `vrc build` that asks for such a program.
pub const OPTION: &str = "--sanitize";

/// What such a program has besides the runtime. It sets the options of the sanitizer.
pub const OPTIONS: (&str, &str) = ("sanitizer.c", include_str!("../parts/sanitizer.c"));

/// The crate of the library that such a program has another one in place of.
const HEAP: &str = "heap";

/// The sources of that other crate, whose blocks come from `malloc`.
pub const HEAP_SOURCES: [(&str, &str); 3] = [
    ("lib.rt", include_str!("../parts/heap/lib.rt")),
    ("alloc.rt", include_str!("../parts/heap/alloc.rt")),
    ("alloc/kept.rt", include_str!("../parts/heap/alloc/kept.rt")),
];

/// The program that finds the names of functions by their addresses. It is a part of macOS.
const ATOS: &str = "/usr/bin/atos";

/// Finds what a command line asks to check.
///
/// # Errors
///
/// If nothing has this name.
pub fn named(name: &str) -> Result<Sanitizer, String> {
    let all = [Sanitizer::Address, Sanitizer::Thread];
    let found = all.into_iter().find(|it| it.name() == name);
    found.ok_or_else(|| format!("`{OPTION}` takes `address` or `thread`, and not `{name}`"))
}

/// The MIR of the library's crates, in their order, for a program that checks itself.
///
/// # Errors
///
/// If something can't be compiled, read or written.
pub fn library(
    toolchain: &Toolchain,
    target: Target,
    run: &Run,
    jobs: NonZeroUsize,
) -> Result<Vec<PathBuf>, Failure> {
    let folder = write_parts(&HEAP_SOURCES, run, HEAP)?;
    let heap = Crate {
        name: HEAP.to_string(),
        root: "lib.rt".to_string(),
        dependencies: ["core", "os", "access"].map(str::to_string).into(),
        edition: 2024,
        features: Vec::new(),
        env: BTreeMap::new(),
        debug_assertions: true,
        library: true,
        sliced: false,
        unproved: Vec::new(),
    };
    let front_end = FrontEnd {
        toolchain,
        run,
        folder: &folder,
        target,
        crates: &[heap],
        harness: None,
        outputs: &[],
        jobs,
    };
    let mut own = front_end.compile()?.bodies;
    let all = STANDARD_LIBRARY.iter().zip(&toolchain.library_bodies);
    let bodies = all.map(|(name, official)| match own.pop_if(|_| *name == HEAP) {
        Some(own) => own,
        None => official.clone(),
    });
    Ok(bodies.collect())
}

/// Runs a program that checks itself, and passes on what it writes to its standard error. Where that names a place in the program
/// by its address, the function gets a name.
///
/// # Errors
///
/// If the program can't be started, or if what it writes can't be passed on.
pub fn watch(program: &Path, arguments: &[String]) -> Result<ExitStatus, String> {
    let run = || {
        let mut command = Command::new(program);
        let mut child = process::start(command.args(arguments).stderr(Stdio::piped()))?;
        let errors = child.stderr.take().expect("it is a pipe");
        pass_on(BufReader::new(errors), program)?;
        child.wait()
    };
    run().map_err(|error| cannot("run", program, error))
}

/// Passes on lines. Those of one stack wait for each other, so that one `atos` names them all.
fn pass_on(lines: impl BufRead, program: &Path) -> io::Result<()> {
    let mut stack = Vec::new();
    for line in lines.split(b'\n') {
        let line = String::from_utf8_lossy(&line?).into_owned();
        if line.trim_start().starts_with('#') {
            stack.push(line);
        } else {
            write_named(&mem::take(&mut stack), program)?;
            write_named(&[line], program)?;
        }
    }
    write_named(&stack, program)
}

/// Writes lines to the standard error, with the names of the functions that they have addresses of.
fn write_named(lines: &[String], program: &Path) -> io::Result<()> {
    let places: Vec<Option<Place>> = lines.iter().map(|line| place_in(line, program)).collect();
    let addresses: Vec<&str> = places.iter().flatten().map(|it| it.address).collect();
    let mut names = names_at(&addresses, program)?.into_iter();
    let mut out = String::new();
    for (line, place) in lines.iter().zip(places) {
        let named = place.and_then(|place| Some(place.with(&names.next()?)));
        out += named.as_ref().unwrap_or(line);
        out.push('\n');
    }
    io::stderr().write_all(out.as_bytes())
}

/// A line of a report that names a place in the program by its address.
struct Place<'a> {
    before: &'a str,
    address: &'a str,
    /// The path of the program and the address, in parentheses, and the rest of the line
    after: &'a str,
}

/// Reads a line. The two sanitizers write `#1 0x000104c40de0  (/path/app:arm64+0x100000de0)` and
/// `#1 <null> <null> (app:arm64+0x100000de0)`.
fn place_in<'a>(line: &'a str, program: &Path) -> Option<Place<'a>> {
    let (start, end) = (line.rfind('(')?, line.rfind(')')?);
    let (path, address) = line.get(start + 1..end)?.rsplit_once(":arm64+")?;
    (Path::new(path).file_name() == program.file_name()).then(|| Place {
        before: line[..start].trim_end(),
        address,
        after: &line[start..],
    })
}

impl Place<'_> {
    /// The line with the name of the function.
    fn with(&self, name: &str) -> String {
        let Place { before, after, .. } = self;
        match before.strip_suffix("<null> <null>") {
            Some(before) => format!("{before}{name} {after}"),
            None => format!("{before} in {name} {after}"),
        }
    }
}

/// The names of the functions at these addresses. There are none if `atos` can't tell, which is no reason to lose the report.
fn names_at(addresses: &[&str], program: &Path) -> io::Result<Vec<String>> {
    if addresses.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = Command::new(ATOS);
    command.args(["-arch", "arm64", "-o"]).arg(program);
    let output = process::output(command.args(addresses))?;
    let names = String::from_utf8_lossy(&output.stdout);
    let names: Vec<String> = names.lines().map(name_in).collect();
    let is_whole = output.status.success() && names.len() == addresses.len();
    Ok(if is_whole { names } else { Vec::new() })
}

/// The function in a line like `0123456789abcdef.app::run (in app) + 32`, or like `app::run (in app) (main.rs:3)` if the debug
/// information has it. Then this gives the place in the source too, unless its line is 0, which stands for none.
fn name_in(line: &str) -> String {
    let (symbol, rest) = line.split_once(" (in ").unwrap_or((line, ""));
    // Our symbols start with a hash.
    let is_hash = |it: &str| it.len() == 16 && it.bytes().all(|byte| byte.is_ascii_hexdigit());
    let name = match symbol.split_once('.') {
        Some((hash, name)) if is_hash(hash) => name,
        _ => symbol,
    };
    match rest.split_once(") (") {
        Some((_, place)) if !place.ends_with(":0)") => {
            format!("{name} {}", place.trim_end_matches(')'))
        }
        _ => name.to_string(),
    }
}
