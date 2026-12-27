//! `vrc prove`: checks the proofs of crates and of programs. `PROVE.md` says what that means.

mod axioms;
mod build_file;
mod child;
mod heavy;
mod inputs;
mod judged;
mod library;
mod official;
mod program;
mod refused;
mod steps;

use crate::build::{clang, outputs_of, place};
use axioms::Lists;
use heavy::Machine;
use library::Library;
use program::Proofs;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use steps::{Runner, beside};
use vrc::compile::Failure;
use vrc::files::cannot;
use vrc::link::{Inputs, install};
use vrc::lock::OutputLock;
use vrc::manifest::{Link, Manifest, STANDARD_LIBRARY};
use vrc::options::{Common, Words};
use vrc::pins::apple_tools;
use vrc::profile::Level;
use vrc::report::Report;
use vrc::toolchain::Toolchain;

const LIBRARY: &str = "--library";
const AGAIN: &str = "--again";
const PROGRAM: &str = "--program";
const COMPARE: &str = "--compare";
const ACCEPT: &str = "--accept";
const RELEASE: &str = "--release";
const OUT: &str = "--out";

/// What the command says about itself.
pub const USAGE: &str = "\
prove   check proofs down to MIR. What is below that is tested, and not proved
  CRATE            prove this crate of the manifest, given the contracts of those that it uses
  --program NAME   prove the program and all of its crates, and build it from the MIR that was checked
    --compare        also compare that MIR with what `build` makes, and fail if any of it differs
    --release        optimize the program for a release
    --out FILE       where the program goes (default: build/proved/NAME beside the manifest)
    --accept         only write the foreign contracts that it takes to axioms.txt beside the manifest, which has to
                     have them. This always fails, since somebody has to read them first
  --library        prove the standard library, which the others need. This is done once for each compiler
    --again          even if it was done before";

/// What a command line asks to prove.
enum Goal {
    Library { again: bool },
    Wanted(Wanted),
}

/// A crate of a manifest that is to be proved.
struct Wanted {
    name: String,
    /// If it is the program, and a verdict is wanted
    verdict: Option<Verdict>,
}

/// What is wanted with a verdict.
struct Verdict {
    is_compared: bool,
    /// Whether the list of its axioms is only written
    is_accepted: bool,
    level: Level,
    /// Where the program goes, unless that is the usual place
    out: Option<PathBuf>,
}

/// Runs the command with the arguments after its name.
pub fn run(arguments: &[String]) -> ExitCode {
    let (goal, common) = match read(arguments) {
        Ok(read) => read,
        Err(problem) => return crate::refuse(&format!("vrc prove: {problem}")),
    };
    let done = match &goal {
        Goal::Library { again } => prove_library(&common, *again),
        Goal::Wanted(wanted) => prove(&common, wanted),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => crate::fail(&failure, common.is_json),
    }
}

fn read(arguments: &[String]) -> Result<(Goal, Common), String> {
    let (own, rest) = match arguments.split_first() {
        Some((name, rest)) if !name.starts_with("--") => (Some(name.clone()), rest),
        _ => (None, arguments),
    };
    let flags = [
        &Common::FLAGS[..],
        &[LIBRARY, AGAIN, COMPARE, RELEASE, ACCEPT],
    ]
    .concat();
    let options = [&Common::OPTIONS[..], &[PROGRAM, OUT]].concat();
    let words = Words::read(rest, &flags, &options, false)?;
    let only_with = |goal: &str, options: &[&str]| {
        let is_there = |option: &&&str| words.has(option) || words.value(option).is_some();
        match options.iter().find(is_there) {
            Some(option) => Err(format!("`{option}` goes only with `{goal}`")),
            None => Ok(()),
        }
    };
    let goal = match (own, words.value(PROGRAM), words.has(LIBRARY)) {
        (Some(name), None, false) => Goal::Wanted(Wanted {
            name,
            verdict: None,
        }),
        (None, Some(name), false) => Goal::Wanted(Wanted {
            name: name.to_string(),
            verdict: Some(Verdict {
                is_compared: words.has(COMPARE),
                is_accepted: words.has(ACCEPT),
                level: if words.has(RELEASE) {
                    Level::Release
                } else {
                    Level::Dev
                },
                out: words.value(OUT).map(PathBuf::from),
            }),
        }),
        (None, None, true) => Goal::Library {
            again: words.has(AGAIN),
        },
        _ => {
            return Err(format!(
                "it needs the name of a crate, `{PROGRAM} NAME` or `{LIBRARY}`, and only one of these"
            ));
        }
    };
    if !words.has(LIBRARY) {
        only_with(LIBRARY, &[AGAIN])?;
    }
    if words.value(PROGRAM).is_none() {
        only_with(PROGRAM, &[COMPARE, RELEASE, OUT, ACCEPT])?;
    }
    Ok((goal, Common::of(&words)?))
}

fn prove_library(common: &Common, again: bool) -> Result<(), Failure> {
    let start = Instant::now();
    let toolchain = Toolchain::own(common.jobs)?;
    let runner = Runner {
        toolchain: &toolchain,
        machine: Machine::of(&common.home),
    };
    // `vrc` may be another one when this ends.
    let statement = judged::statement(&toolchain);
    let run = crate::check::start(&common.store)?;
    let (library, is_new) = Library::prove(&library::Request {
        toolchain: &toolchain,
        runner: &runner,
        home: &common.home,
        run: &run,
        jobs: common.jobs,
        again,
    })?;
    let (costs, all) = library.costs();
    for (name, cost) in costs {
        println!("{name}: {cost}");
    }
    let when = if is_new {
        ""
    } else {
        "was already there, and "
    };
    println!("the standard library {when}took {all}");
    println!("{statement}");
    let folder = library.folder().display();
    eprintln!(
        "vrc: the proofs are in {folder} ({:.1} s)",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Proves a crate or the program of a manifest.
fn prove(common: &Common, wanted: &Wanted) -> Result<(), Failure> {
    let start = Instant::now();
    let Wanted { name, verdict } = wanted;
    let sources = crate::check::folder_of(&common.manifest);
    let copy = place(&sources.join("build/proofs/library"))?;
    let folder = copy.parent().expect("it is in a folder");
    let _lock = OutputLock::take(folder, |owner| {
        let folder = folder.display();
        eprintln!("vrc: waiting for another proof in {folder}: {owner}");
    })?;
    let programs = place(&sources.join("build/proved"))?;
    // These are among the sources of a crate if its root module is beside the manifest.
    let mut outputs = vec![
        folder.to_path_buf(),
        OutputLock::file_for(folder),
        programs.clone(),
    ];

    let manifest = Manifest::read(&common.manifest).map_err(|error| error.to_string())?;
    let crates = needed(&manifest, name, verdict.is_some())?;
    program::check(&manifest, &crates)?;
    let output = match verdict {
        Some(verdict) => {
            let usual = || programs.join(name);
            let output = place(&verdict.out.clone().unwrap_or_else(usual))?;
            outputs.extend(outputs_of(output.clone()));
            output
        }
        None => programs,
    };
    let toolchain = Toolchain::own(common.jobs)?;
    // `vrc` may be another one when this ends.
    let statement = judged::statement(&toolchain);
    let run = crate::check::start(&common.store)?;
    let library = Library::copied(&toolchain, &common.store, &copy, common.jobs)?;
    let compiled =
        crate::check::compile(common, manifest.target, &crates, &toolchain, &run, &outputs)?;
    let proofs = Proofs {
        manifest: &manifest,
        crates: &crates,
        compiled: &compiled,
        toolchain: &toolchain,
        library: &library,
        runner: &Runner {
            toolchain: &toolchain,
            machine: Machine::of(&common.home),
        },
        sources,
        folder,
        outputs: &outputs,
        is_for_verdict: verdict.is_some(),
        jobs: common.jobs,
    };
    let Some(Verdict {
        is_compared,
        is_accepted,
        level,
        ..
    }) = verdict
    else {
        let given = proofs.prove_one(name)?;
        if !given.crates.is_empty() {
            println!(
                "this takes the contracts of these crates, and says nothing of their proofs: {}",
                given.crates.join(", ")
            );
        }
        if !given.functions.is_empty() {
            println!(
                "this takes the contracts of these foreign functions, which nothing checks: {}",
                given.functions.join(", ")
            );
        }
        println!("crate `{name}`: {statement}");
        let seconds = start.elapsed().as_secs_f64();
        eprintln!("vrc: proved the crate in {seconds:.2} s");
        return Ok(());
    };

    let checked = proofs.verdict()?.path;
    let has_axioms = !manifest.axioms.is_empty();
    let lists = Lists {
        program: name,
        folder: sources,
        of_verdict: has_axioms.then(|| beside(&checked, axioms::BESIDE)),
    };
    if *is_accepted {
        return Err(lists.accept()?);
    }
    let taken = lists.compare()?;
    check_calls(name, &checked, &taken)?;
    if *is_compared {
        compare(name, &checked)?;
    }
    let tools = apple_tools(&common.home)?;
    let clang = clang(&tools, *level, None, &manifest);
    let objects = clang.compile(name, false, &[checked], &run, common.jobs)?;
    // The runtime is all that is linked to a program with a verdict.
    let runtime = Inputs::of(toolchain.runtime.clone());
    let linked = clang.link(name, &objects.files, &runtime, &run, common.jobs)?;
    install(&linked, &output)?;
    if !taken.is_empty() {
        println!(
            "this is only true if the contracts of these foreign functions are, which {} has: {}",
            axioms::FILE,
            taken.join(", ")
        );
    }
    println!("program `{name}`: {statement}");
    eprintln!(
        "vrc: proved the program and built {} from the checked MIR in {:.2} s",
        output.display(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The crates that are needed to prove one, each after those that it depends on.
fn needed(
    manifest: &Manifest,
    name: &str,
    has_verdict: bool,
) -> Result<Vec<vrc::manifest::Crate>, String> {
    if STANDARD_LIBRARY.contains(&name) {
        return Err(format!(
            "`{name}` is a crate of the standard library. To prove that, run: vrc prove {LIBRARY}"
        ));
    }
    let own = manifest.crates.iter().find(|own| own.name == name);
    let own = own.ok_or_else(|| format!("the manifest has no crate `{name}`"))?;
    if has_verdict {
        manifest.check_runs_here()?;
        if manifest.program != name {
            return Err(format!(
                "the program of this manifest is `{}`, and not `{name}`",
                manifest.program
            ));
        }
        if own.library {
            return Err(format!(
                "the program `{name}` has no main, so there is no verdict of it"
            ));
        }
        // No verdict covers what else is in a program, and that could change what the crates do.
        let Link {
            c,
            frameworks,
            archives,
            bundle,
        } = &manifest.link;
        if !(c.is_empty() && frameworks.is_empty() && archives.is_empty() && bundle.is_none()) {
            return Err(format!(
                "the program `{name}` has something under `link`, and this vrc can't prove such ones yet"
            ));
        }
    }
    // Those that the crate needs, as if it were the program.
    let of_crate = Manifest {
        program: name.to_string(),
        ..manifest.clone()
    };
    Ok(of_crate.needed_crates())
}

/// Checks that the program of a verdict calls C only by the functions whose contracts are its axioms. Nothing was proved of any
/// other call of C.
fn check_calls(name: &str, path: &Path, axioms: &[String]) -> Result<(), Failure> {
    let file = fs::read(path).map_err(|error| cannot("read", path, error))?;
    let found = translate::file::verdict::crossings(&file);
    let mut found = found.map_err(|bad| cannot("read", path, bad.0))?;
    let mut problems = Vec::new();
    for axiom in axioms {
        match found.iter().position(|it| it == axiom) {
            Some(at) => drop(found.swap_remove(at)),
            None => problems.push(format!(
                "the contract of `{axiom}` is an axiom of this verdict, but its MIR doesn't say how to call that"
            )),
        }
    }
    found.sort();
    problems.extend(found.iter().map(|it| {
        format!(
            "the source has a static that is like the compiler's record of how `{it}` crosses to C. That is no axiom of this \
             verdict, so what the record says would be neither proved nor assumed"
        )
    }));
    if problems.is_empty() {
        return Ok(());
    }
    let reports = problems.into_iter();
    Err(Failure::Program(
        reports
            .map(|problem| Report::plain(Some(name), problem))
            .collect(),
    ))
}

/// Compares the MIR of a verdict with that of the build that gave its hints.
fn compare(name: &str, path: &Path) -> Result<(), Failure> {
    let file = fs::read(path).map_err(|error| cannot("read", path, error))?;
    let found =
        translate::file::verdict::compare(&file).map_err(|bad| cannot("read", path, bad.0))?;
    println!(
        "program `{name}`: {} items have the MIR that `vrc build` makes of them",
        found.same
    );
    let mut reports = Vec::new();
    for (names, problem) in [
        (
            &found.different,
            "has other MIR in the verdict than `vrc build` makes of it",
        ),
        (
            &found.missing,
            "is in the verdict, but `vrc build` makes nothing of that name",
        ),
    ] {
        reports.extend(
            names
                .iter()
                .map(|item| Report::plain(Some(name), format!("`{item}` {problem}"))),
        );
    }
    if reports.is_empty() {
        Ok(())
    } else {
        Err(Failure::Program(reports))
    }
}
