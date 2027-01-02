//! `vrc`: checks, builds, runs, tests and proves a Rattle program. Each command has its own file.

mod build;
mod check;
mod clean;
mod prove;
mod run;
mod test;

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use vrc::compile::Failure;
use vrc::lock::OutputLock;
use vrc::options::Common;
use vrc::report::Report;
use vrc::toolchain::Toolchain;

/// What each command says about itself and its options. A command changes only its own.
const USAGES: [&str; 7] = [
    check::USAGE,
    build::USAGE,
    run::USAGE,
    clean::USAGE,
    test::USAGE,
    prove::USAGE,
    Common::USAGE,
];

/// The exit code for a program that is wrong, or for anything else that a command could not do.
const FAILED: u8 = 1;

/// The exit code for a command line that `vrc` cannot carry out.
const CANNOT_CARRY_OUT: u8 = 2;

fn main() -> ExitCode {
    let arguments = std::env::args_os().skip(1).map(OsString::into_string);
    let Ok(arguments) = arguments.collect::<Result<Vec<String>, _>>() else {
        return refuse("vrc: an argument isn't UTF-8");
    };
    let Some((command, rest)) = arguments.split_first() else {
        return refuse(&usage());
    };
    match command.as_str() {
        "check" => check::run(rest),
        "build" => build::run(rest),
        "run" => run::run(rest),
        "clean" => clean::run(rest),
        "test" => test::run(rest),
        "prove" => prove::run(rest),
        "--help" if rest.is_empty() => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        "--version" if rest.is_empty() => {
            println!("vrc {}{}", env!("CARGO_PKG_VERSION"), translate::VARIANT);
            ExitCode::SUCCESS
        }
        _ => refuse(&format!(
            "vrc: no command is named `{command}`\n{}",
            usage()
        )),
    }
}

/// Reads the toolchain that this program is in, which every command does first that uses one. If somebody works on that one,
/// the first line says so, since what goes wrong may then be the fault of an edit.
fn toolchain(common: &Common) -> Result<Toolchain, String> {
    let toolchain = Toolchain::own(&common.home, common.jobs)?;
    if toolchain.is_development {
        eprintln!("vrc: this toolchain is in development, and is no release");
    }
    Ok(toolchain)
}

/// Waits until nobody else writes an output, and lets nobody do so as long as the lock is there. Somebody may have built another
/// toolchain while this has waited, so then that is read.
fn take_lock(
    common: &Common,
    toolchain: &mut Toolchain,
    output: &Path,
    what: &str,
) -> Result<OutputLock, String> {
    let mut has_waited = false;
    let lock = OutputLock::take(output, |owner| {
        has_waited = true;
        let output = output.display();
        eprintln!("vrc: waiting for another {what} {output}: {owner}");
    })?;
    if has_waited {
        *toolchain = Toolchain::own(&common.home, common.jobs)?;
    }
    Ok(lock)
}

fn usage() -> String {
    format!(
        "usage: vrc COMMAND [OPTION]...\n       vrc --version\n\n{}",
        USAGES.join("\n\n")
    )
}

/// Reports why nothing was done.
fn refuse(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(CANNOT_CARRY_OUT)
}

/// Reports what went wrong, as the compiler wrote it or as JSON.
fn fail(failure: &Failure, is_json: bool) -> ExitCode {
    let other;
    let reports = match failure {
        Failure::Program(reports) => reports.as_slice(),
        Failure::Other(problem) => {
            other = [Report::plain(None, problem.clone())];
            &other
        }
    };
    for report in reports {
        if is_json {
            report
                .json_lines()
                .iter()
                .for_each(|line| println!("{line}"));
        } else {
            eprintln!("{report}\n");
        }
    }
    ExitCode::from(FAILED)
}
