//! `vrc check`: checks the types and the ownership of the crates of a program, and writes no executable.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use vrc::compile::{Compiled, Failure, FrontEnd};
use vrc::files::cannot;
use vrc::manifest::{Crate, Manifest, Target};
use vrc::options::{Common, Words};
use vrc::store::Run;
use vrc::toolchain::Toolchain;

/// What the command says about itself.
pub const USAGE: &str = "\
check   check the types and the ownership of all crates of a program";

/// Runs the command with the arguments after its name.
pub fn run(arguments: &[String]) -> ExitCode {
    let common = Words::read(arguments, &Common::FLAGS, &Common::OPTIONS, false);
    let common = match common.and_then(|words| Common::of(&words)) {
        Ok(common) => common,
        Err(problem) => return crate::refuse(&format!("vrc check: {problem}")),
    };
    let start = Instant::now();
    match check(&common) {
        Ok(Compiled { steps, run, .. }) => {
            let seconds = start.elapsed().as_secs_f64();
            eprintln!(
                "vrc: checked the program in {seconds:.2} s ({run} of {steps} steps weren't in the store)"
            );
            ExitCode::SUCCESS
        }
        Err(failure) => crate::fail(&failure, common.is_json),
    }
}

fn check(common: &Common) -> Result<Compiled, Failure> {
    let manifest = Manifest::read(&common.manifest).map_err(|error| error.to_string())?;
    let toolchain = Toolchain::own(common.jobs)?;
    let run = start(&common.store)?;
    let Manifest { target, crates, .. } = &manifest;
    compile(common, *target, crates, &toolchain, &run, &[])
}

/// Starts to use a store.
pub(crate) fn start(store: &Path) -> Result<Run, String> {
    Run::start(store).map_err(|error| cannot("use", store, error))
}

/// Compiles crates of the program that a command names.
pub(crate) fn compile(
    common: &Common,
    target: Target,
    crates: &[Crate],
    toolchain: &Toolchain,
    run: &Run,
    outputs: &[PathBuf],
) -> Result<Compiled, Failure> {
    let front_end = FrontEnd {
        toolchain,
        run,
        folder: folder_of(&common.manifest),
        target,
        crates,
        harness: None,
        outputs,
        jobs: common.jobs,
    };
    front_end.compile()
}

/// The folder of a manifest, from which its paths are.
pub(crate) fn folder_of(manifest: &Path) -> &Path {
    match manifest.parent() {
        Some(folder) if folder != Path::new("") => folder,
        _ => Path::new("."),
    }
}
