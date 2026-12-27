//! Translates MIR to LLVM's textual IR. MIR is what the compiler of Rattle makes of a program once it has
//! checked its types and borrows.

mod arith;
mod body;
mod c;
mod collect;
mod debug;
mod emit;
mod facts;
pub mod file;
mod folds;
mod image;
mod memory;
pub mod mir;
pub mod modules;
mod names;
mod references;
pub mod sha256;
mod shared;
mod tables;
pub mod target;
#[cfg(test)]
mod tests;
mod types;

use collect::Start;
pub use emit::INSISTENT_SIZE;
use file::references::References;
use file::{Bodies, Version};
use mir::ItemId;
use modules::{Module, Split};
use shared::{Threads, for_each, lock, on_threads};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, io};
use target::Target;
use types::Program;

/// What `--version` has after the version, for this program and for each that has this library in it. A build
/// with the feature `weak-atomics` translates wrongly on purpose, and must not be released.
pub const VARIANT: &str = if cfg!(feature = "weak-atomics") {
    " weak-atomics"
} else {
    ""
};

/// The deepest nesting that a file may allow its types. Layouts are found by recursion, which takes stack.
/// The official compiler allows 128 unless it is told otherwise.
const MAX_TYPE_DEPTH: u32 = 1024;

/// The most threads that a translation may have, which is far more than any computer has use for. macOS lets a
/// process start 6144, and its kernel panicked when one had that many with stacks as large as these.
const MAX_THREADS: usize = 256;

/// How many arguments have names in C's declaration of each function that takes any number of them, by the function's
/// name. A declaration in Rattle can't say it, and Apple's ARM64 passes the others in another way.
pub type Variadics = HashMap<String, usize>;

/// What a program checks of its own accesses of memory while it runs. LLVM adds the checks to each function that asks for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sanitizer {
    /// That each is to memory that is allocated
    Address,
    /// That no two threads access the same memory in no order, unless both only read it
    Thread,
}

impl Sanitizer {
    /// The name that LLVM and clang have for it.
    pub fn name(self) -> &'static str {
        match self {
            Sanitizer::Address => "address",
            Sanitizer::Thread => "thread",
        }
    }
}

/// What a program is translated from.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    /// The platform that the program is for.
    pub target: &'static Target,
    /// The crate whose `main` starts the program, or that is a library.
    pub crate_name: &'a str,
    /// Whether the program has no `main`, and C calls the functions that it exports.
    pub is_library: bool,
    /// The files of all its crates. A crate may also have a file with what its functions borrow (`file::references`). LLVM is told
    /// of that, if the crate has no `unsafe`.
    pub paths: &'a [PathBuf],
    pub variadics: &'a Variadics,
    /// Whether the modules say which functions and lines of the source they are from. It changes nothing else in them.
    pub has_debug_info: bool,
    /// What the program is to check while it runs, if anything.
    pub sanitizer: Option<Sanitizer>,
    /// Whether a function that ends with a call keeps its frame until that has returned. Without it, LLVM makes a loop of a
    /// function that calls itself without end, which then never runs out of stack. Callers are also missing in crash reports.
    pub keeps_frames: bool,
}

/// Translates a program to modules in a folder. If anything is wrong, it gives all of that and writes no file. The
/// number of threads changes nothing but the time that it takes.
pub fn ir(sources: Sources, output: &Path, threads: NonZeroUsize) -> Result<(), Vec<String>> {
    ir_on(sources, output, Threads::new(threads.get()))
}

fn ir_on(sources: Sources, output: &Path, threads: Threads) -> Result<(), Vec<String>> {
    // Modules of an earlier program would be linked with those of this one, or be taken for them. They go
    // first, so that none is left however this ends.
    fs::create_dir_all(output).map_err(|error| vec![failed(output, error)])?;
    remove_modules(output).map_err(|(path, error)| vec![failed(&path, error)])?;
    let write = |module: Module| {
        let path = output.join(format!("{}.ll", module.name));
        fs::write(&path, module.text).map_err(|error| failed(&path, error))
    };
    let translated = translate_on(sources, threads, write);
    translated.map(drop).map_err(|mut problems| {
        // Those that are written already are only a part of the program.
        if let Err((path, error)) = remove_modules(output) {
            problems.push(failed(&path, error));
        }
        problems
    })
}

fn failed(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// Removes every module that is in a folder. If that fails, it gives what couldn't be read or removed.
fn remove_modules(folder: &Path) -> Result<(), (PathBuf, io::Error)> {
    let of_folder = |error| (folder.to_path_buf(), error);
    for entry in fs::read_dir(folder).map_err(of_folder)? {
        let path = entry.map_err(of_folder)?.path();
        if path.extension().is_some_and(|extension| extension == "ll") {
            fs::remove_file(&path).map_err(|error| (path, error))?;
        }
    }
    Ok(())
}

/// Translates a program, and gives each module to `take`. That is called on several threads, in no particular
/// order, and only if the program can be translated. The number of threads changes nothing else. This gives the names
/// by which C can call functions of the program, in order, or all that is wrong, also what `take` says is.
pub fn translate(
    sources: Sources,
    threads: NonZeroUsize,
    take: impl Fn(Module) -> Result<(), String> + Sync,
) -> Result<Vec<String>, Vec<String>> {
    translate_on(sources, Threads::new(threads.get()), take)
}

fn translate_on(
    sources: Sources,
    threads: Threads,
    take: impl Fn(Module) -> Result<(), String> + Sync,
) -> Result<Vec<String>, Vec<String>> {
    check_count(threads)?;
    // Even to forget what was read takes a large stack.
    let done = on_threads(threads.at_most(1), |_| {
        let crates = read(sources.paths, threads).map_err(no_thread)??;
        let main = ItemId::root(sources.crate_name).child("main");
        translate_read(&crates, sources, main, threads, &take)
    });
    let mut done = done.map_err(no_thread)?;
    done.pop().expect("it was done on one thread")
}

fn no_thread(error: io::Error) -> Vec<String> {
    vec![format!("no thread can be started: {error}")]
}

fn check_count(threads: Threads) -> Result<(), Vec<String>> {
    let count = threads.count();
    if count > MAX_THREADS {
        return Err(vec![format!(
            "{count} threads are asked for, but no more than {MAX_THREADS} can be"
        )]);
    }
    Ok(())
}

/// Translates the program that was read from these sources, and gives each module to `take`. Unless it is a library, it
/// starts with the function `main`.
fn translate_read(
    crates: &[Bodies],
    sources: Sources,
    main: ItemId,
    threads: Threads,
    take: impl Fn(Module) -> Result<(), String> + Sync,
) -> Result<Vec<String>, Vec<String>> {
    let program = Program::new(crates, sources)?;
    let start = start_of(&program, sources, main).map_err(|problem| vec![problem])?;
    c::export::check(&program, sources.is_library)?;
    let target = sources.target;
    let records = collect::translate(&program, target, start, threads).map_err(no_thread)??;
    let split = Split::new(records, &program.crates, threads).map_err(no_thread)??;
    let print = |number| take(split.print(number, target));
    let taken = for_each(threads, split.count(), print).map_err(no_thread)?;
    let problems: Vec<String> = taken.into_iter().filter_map(Result::err).collect();
    if !problems.is_empty() {
        return Err(problems);
    }
    let exports = program.border.exports();
    let mut names: Vec<String> = exports.map(|(_, name)| name.to_string()).collect();
    names.sort();
    Ok(names)
}

/// Translates files that are each a whole program (`file::program`) to modules in one folder, so that all of the
/// programs can be linked together: the symbols of each start with the name of its file, and so do its modules. The
/// function to call for one is `NAME.rattle_main`. This gives all that is wrong, after the path of the file that has
/// it. Such a file gets no module, and all others do. `Sources` says what it means that functions keep their frames.
pub fn programs(
    target: &'static Target,
    paths: &[PathBuf],
    output: &Path,
    threads: NonZeroUsize,
    keeps_frames: bool,
) -> Result<(), Vec<String>> {
    let threads = Threads::new(threads.get());
    check_count(threads)?;
    let names = program_names(paths)?;
    fs::create_dir_all(output).map_err(|error| vec![failed(output, error)])?;
    remove_modules(output).map_err(|(path, error)| vec![failed(&path, error)])?;
    let one =
        |number: usize| write_program(target, &paths[number], names[number], output, keeps_frames);
    let done = for_each(threads, paths.len(), one).map_err(no_thread)?;
    let mut problems = Vec::new();
    for (path, result) in paths.iter().zip(done) {
        for problem in result.err().unwrap_or_default() {
            problems.push(format!("{}: {problem}", path.display()));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Translates the program that a file is, and writes its modules, with this name in front of their own names and of
/// their symbols.
fn write_program(
    target: &'static Target,
    path: &Path,
    name: &str,
    output: &Path,
    keeps_frames: bool,
) -> Result<(), Vec<String>> {
    let bytes = fs::read(path).map_err(|error| vec![error.to_string()])?;
    let bodies =
        file::program::read(&bytes).map_err(|bad| vec![format!("{}, at byte {}", bad.0, bad.1)])?;
    // Nothing is written before it is known that all of the program can be.
    let modules = Mutex::new(Vec::new());
    let keep = |module| {
        lock(&modules).push(module);
        Ok(())
    };
    let sources = Sources {
        target,
        crate_name: file::program::CRATE,
        is_library: false,
        paths: &[path.to_path_buf()],
        variadics: &Variadics::new(),
        // It isn't made from any source.
        has_debug_info: false,
        sanitizer: None,
        keeps_frames,
    };
    let crates = std::slice::from_ref(&bodies);
    let main = bodies.roots[0];
    let exports = translate_read(crates, sources, main, Threads::new(1), keep)?;
    if !exports.is_empty() {
        // Another program in the same executable may export the same name.
        let names = exports.join("`, `");
        return Err(vec![format!(
            "exporting `{names}` isn't supported here, where many programs are linked together"
        )]);
    }
    for module in modules.into_inner().expect("its one thread has ended") {
        let number = &module.name[file::program::CRATE.len()..];
        let path = output.join(format!("{name}{number}.ll"));
        let text = names::with_program(&module.text, name);
        fs::write(&path, text).map_err(|error| vec![failed(&path, error)])?;
    }
    Ok(())
}

/// The names of programs, which are those of their files. Fails if one can't be part of a symbol and of a file's name,
/// or if two are the same.
fn program_names(paths: &[PathBuf]) -> Result<Vec<&str>, Vec<String>> {
    let (mut names, mut known) = (Vec::new(), HashSet::new());
    for path in paths {
        let name = path.file_stem().and_then(OsStr::to_str);
        let Some(name) = name.filter(|name| modules::is_file_name(name)) else {
            return Err(vec![format!(
                "{}: no program can have this name",
                path.display()
            )]);
        };
        // Most disks of a Mac take two names for one if only their case differs.
        if !known.insert(name.to_ascii_lowercase()) {
            return Err(vec![format!(
                "{}: another program has this name",
                path.display()
            )]);
        }
        names.push(name);
    }
    Ok(names)
}

/// Where a program starts, whose `main` would have this id.
fn start_of(program: &Program, sources: Sources, main: ItemId) -> Result<Start, String> {
    let crate_name = sources.crate_name;
    match (program.functions.contains_key(&main), sources.is_library) {
        (true, false) => Ok(Start::Main(main)),
        (true, true) => Err(format!(
            "the crate `{crate_name}` has a `main`, so it can't be a library"
        )),
        (false, false) => Err(format!(
            "the crate `{crate_name}` has no `main` that starts the program"
        )),
        (false, true) => {
            let home = program.crates.iter().position(|name| *name == crate_name);
            let home = home.ok_or_else(|| format!("no file is of the crate `{crate_name}`"))?;
            Ok(Start::Library(home))
        }
    }
}

/// What one of the files has.
enum Found {
    Bodies(Bodies),
    References(References),
}

/// Reads the files of a program's crates, and gives the crates in the same order.
fn read(paths: &[PathBuf], threads: Threads) -> io::Result<Result<Vec<Bodies>, Vec<String>>> {
    let read = |path: &PathBuf| {
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let found = if file::is_references(&bytes) {
            file::references::read(&bytes).map(Found::References)
        } else {
            file::read(&bytes).map(Found::Bodies)
        };
        found.map_err(|bad| format!("{}: {}, at byte {}", path.display(), bad.0, bad.1))
    };
    // The largest come first, so that no thread is left with one when the others are done.
    let size = |path: &PathBuf| fs::metadata(path).map_or(0, |it| it.len());
    let mut order: Vec<(u64, usize)> = paths.iter().map(size).zip(0..).collect();
    order.sort_unstable_by_key(|(size, _)| Reverse(*size));
    let read_next = |number: usize| {
        let (_, own) = order[number];
        (own, read(&paths[own]))
    };
    let mut all = for_each(threads, paths.len(), read_next)?;
    all.sort_unstable_by_key(|(own, _)| *own);

    let (mut crates, mut own_paths) = (Vec::new(), Vec::new());
    let (mut references, mut problems) = (Vec::new(), Vec::new());
    for (own, result) in all {
        match result {
            Ok(Found::Bodies(bodies)) => {
                crates.push(bodies);
                own_paths.push(paths[own].clone());
            }
            Ok(Found::References(found)) => references.push(found),
            Err(problem) => problems.push(problem),
        }
    }
    if problems.is_empty() {
        problems.extend(mismatch(&own_paths, &crates).or_else(|| stale(&own_paths, &crates)));
    }
    references::give(&mut crates, references);
    Ok(if problems.is_empty() {
        Ok(crates)
    } else {
        Err(problems)
    })
}

/// What is wrong with the versions of these files, which is that a crate was compiled with another version of
/// one that it uses. MIR has only the positions of fields, variants and methods, so such crates could be put
/// together without a word. This is `check` in `compiler/backend/link/versions/src/lib.rt`.
fn stale(paths: &[PathBuf], crates: &[Bodies]) -> Option<String> {
    let mut names = HashMap::new();
    for (path, bodies) in paths.iter().zip(crates) {
        let Some((name, _)) = bodies.versions.own.first() else {
            return Some(format!(
                "{} doesn't say which crate it is of",
                path.display()
            ));
        };
        if let Some(other) = names.insert(name, path) {
            let (other, path) = (other.display(), path.display());
            return Some(format!("{other} and {path} are both of the crate `{name}`"));
        }
    }
    let all_own = crates.iter().flat_map(|bodies| &bodies.versions.own);
    let current: HashSet<u64> = all_own.map(|(_, hash)| *hash).collect();
    paths.iter().zip(crates).find_map(|(path, bodies)| {
        let is_other = |(_, hash): &&Version| !current.contains(hash);
        let (name, _) = bodies.versions.used.iter().find(is_other)?;
        let path = path.display();
        Some(match names.get(name) {
            Some(own) => format!(
                "{path} was compiled with another version of the crate `{name}` than {}",
                own.display()
            ),
            None => format!("{path} uses the crate `{name}`, whose file isn't given"),
        })
    })
}

/// Why these files can't be of one program, if they can't.
fn mismatch(paths: &[PathBuf], crates: &[Bodies]) -> Option<String> {
    let mut all = paths.iter().map(|path| path.display()).zip(crates);
    let (first_path, first) = all.next()?;
    if first.max_type_depth > MAX_TYPE_DEPTH {
        let depth = first.max_type_depth;
        return Some(format!(
            "{first_path}: its types may nest {depth} deep, but no more than {MAX_TYPE_DEPTH} is supported"
        ));
    }
    all.find_map(|(path, bodies)| {
        let what = if bodies.compiler != first.compiler {
            "different compilers wrote them"
        } else if bodies.max_type_depth != first.max_type_depth {
            "their types may nest to different depths"
        } else {
            return None;
        };
        Some(format!(
            "{first_path} and {path} can't be of one program: {what}"
        ))
    })
}
