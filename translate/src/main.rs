// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! `translate`: makes LLVM IR of a program that the compiler has checked.

use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::available_parallelism;
use translate::target::{AARCH64_MACOS, ALL, Target};
use translate::{Sources, Variadics};

const USAGE: &str = "usage: translate ir [--target NAME] [--threads COUNT] [--keep-frames] [--variadic NAME=COUNT]... [--no-debug-info] [--library] \
                     CRATE OUTPUT_FOLDER FILE.bodies... [FILE.references]...\n       \
                     translate programs [--target NAME] [--threads COUNT] [--keep-frames] OUTPUT_FOLDER PROGRAM...\n       \
                     translate --version\n\n\
                     --target: the platform that the program is for, which is `aarch64-macos` unless it is given\n\
                     --keep-frames: a function that ends with a call keeps its frame, as in a build for development\n\
                     --variadic: the function NAME of C takes any number of arguments after COUNT with names\n\
                     --no-debug-info: the modules don't say which functions and lines of the source they are from\n\
                     --library: the crate has no `main`, and C calls the functions that the program exports";

/// The exit code for a program that can't be translated.
const REFUSED: u8 = 1;

/// The exit code for a command line that `translate` can't carry out.
const CANNOT_CARRY_OUT: u8 = 2;

/// The options of `translate ir`.
struct Options {
    target: &'static Target,
    threads: NonZeroUsize,
    variadics: Variadics,
    has_debug_info: bool,
    keeps_frames: bool,
    is_library: bool,
}

impl Options {
    /// Takes the options that these arguments start with, or says which makes no sense.
    fn take(arguments: &mut Vec<OsString>) -> Result<Self, String> {
        let mut options = Options {
            target: &AARCH64_MACOS,
            threads: available_parallelism().unwrap_or(NonZeroUsize::MIN),
            variadics: Variadics::new(),
            has_debug_info: true,
            keeps_frames: false,
            is_library: false,
        };
        while let [option, value, ..] = &arguments[..] {
            let flag = match option.to_str() {
                Some("--no-debug-info") => Some((&mut options.has_debug_info, false)),
                Some("--keep-frames") => Some((&mut options.keeps_frames, true)),
                Some("--library") => Some((&mut options.is_library, true)),
                _ => None,
            };
            if let Some((flag, value)) = flag {
                *flag = value;
                arguments.remove(0);
                continue;
            }
            let value = value.to_str();
            if option == "--target" {
                options.target = value.and_then(Target::named).ok_or_else(|| {
                    let names = ALL.map(|target| target.name).join("`, `");
                    format!("`--target` needs one of `{names}`")
                })?;
            } else if option == "--threads" {
                let count = value.and_then(|value| value.parse().ok());
                options.threads = count.ok_or("`--threads` needs a number that isn't 0")?;
            } else if option == "--variadic" {
                let entry = value.and_then(|value| value.rsplit_once('='));
                let entry = entry.and_then(|(name, count)| Some((name, count.parse().ok()?)));
                let (name, count) = entry.ok_or("`--variadic` needs a name, `=` and a number")?;
                if options.variadics.insert(name.into(), count).is_some() {
                    return Err("`--variadic` is given twice for one name".into());
                }
            } else {
                break;
            }
            arguments.drain(..2);
        }
        Ok(options)
    }
}

/// Says why the command line can't be carried out.
fn complain(why: &str) -> ExitCode {
    eprintln!("{why}");
    ExitCode::from(CANNOT_CARRY_OUT)
}

/// Runs `translate ir` with the arguments after that.
fn ir(mut arguments: Vec<OsString>) -> ExitCode {
    let options = match Options::take(&mut arguments) {
        Ok(options) => options,
        Err(why) => return complain(&format!("error: {why}")),
    };
    let [crate_name, output, files @ ..] = &arguments[..] else {
        return complain(USAGE);
    };
    if files.is_empty() {
        return complain(USAGE);
    }
    let Some(crate_name) = crate_name.to_str() else {
        return complain("error: the name of the crate isn't UTF-8");
    };
    let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let sources = Sources {
        target: options.target,
        crate_name,
        is_library: options.is_library,
        paths: &paths,
        variadics: &options.variadics,
        has_debug_info: options.has_debug_info,
        sanitizer: None,
        keeps_frames: options.keeps_frames,
    };
    report(translate::ir(sources, Path::new(output), options.threads))
}

/// Runs `translate programs` with the arguments after that.
fn programs(mut arguments: Vec<OsString>) -> ExitCode {
    let options = match Options::take(&mut arguments) {
        Ok(options) => options,
        Err(why) => return complain(&format!("error: {why}")),
    };
    if !options.variadics.is_empty() || !options.has_debug_info || options.is_library {
        return complain(
            "error: `translate programs` only has the options `--target`, `--threads` and `--keep-frames`",
        );
    }
    let [output, files @ ..] = &arguments[..] else {
        return complain(USAGE);
    };
    if files.is_empty() {
        return complain(USAGE);
    }
    let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let output = Path::new(output);
    let Options {
        target,
        threads,
        keeps_frames,
        ..
    } = options;
    report(translate::programs(
        target,
        &paths,
        output,
        threads,
        keeps_frames,
    ))
}

/// Says all that is wrong, if anything is.
fn report(result: Result<(), Vec<String>>) -> ExitCode {
    let Err(problems) = result else {
        return ExitCode::SUCCESS;
    };
    for problem in problems {
        eprintln!("error: {problem}");
    }
    ExitCode::from(REFUSED)
}

fn main() -> ExitCode {
    let mut arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    match &arguments[..] {
        [command, ..] if command == "ir" => ir(arguments.split_off(1)),
        [command, ..] if command == "programs" => programs(arguments.split_off(1)),
        [option] if option == "--version" => {
            println!(
                "translate {}{}",
                env!("CARGO_PKG_VERSION"),
                translate::VARIANT
            );
            ExitCode::SUCCESS
        }
        _ => complain(USAGE),
    }
}
