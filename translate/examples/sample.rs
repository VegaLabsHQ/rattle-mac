//! Writes a crate whose program has about as many functions as asked, all of them the compiler's own, to see
//! how long a program of that size takes.
//!
//! `sample PACK COUNT FOLDER` writes `FOLDER/sample.bodies`, and says how to translate it.

#[allow(dead_code)]
#[path = "../tests/support/bodies.rs"]
mod bodies;
#[allow(dead_code)]
#[path = "../tests/support/build.rs"]
mod build;
#[allow(dead_code)]
#[path = "../tests/support/encode.rs"]
mod encode;

use bodies::Crate;
use build::Builder;
use encode::{function, rvalue, statement, ty};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs, thread};
use translate::file::{self, Bodies};
use translate::{Sources, Variadics};

/// A crate `sample` whose `main` has a pointer to each of these functions.
fn sample(like: &Bodies, functions: &[u64]) -> Vec<u8> {
    let mut own = Crate::new("sample");
    own.compiler.clone_from(&like.compiler);
    own.max_type_depth = like.max_type_depth;
    let mut main = Builder::new(&[], ty::u8());
    let pointer = main.variable(ty::non_null());
    for id in functions {
        let named = rvalue::function_pointer(function(*id, &[]));
        main.add(statement::assign(pointer, named));
    }
    own.function("main", main.done());
    own.file()
}

/// How many functions a program has. A copy of an inline one doesn't count again.
fn count(paths: &[PathBuf]) -> Result<usize, String> {
    let threads = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let (own, copies) = (AtomicUsize::new(0), std::sync::Mutex::default());
    let sources = Sources {
        target: &translate::target::AARCH64_MACOS,
        crate_name: "sample",
        is_library: false,
        paths,
        variadics: &Variadics::new(),
        has_debug_info: true,
        sanitizer: None,
        keeps_frames: false,
    };
    translate::translate(sources, threads, |module| {
        for line in module.text.lines() {
            if line.starts_with("define linkonce_odr ") {
                let symbol = line.split('"').nth(1).unwrap_or_default().to_string();
                let copies: &std::sync::Mutex<std::collections::HashSet<String>> = &copies;
                copies.lock().expect("no thread panics").insert(symbol);
            } else if line.starts_with("define ") {
                own.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    })
    .map_err(|problems| problems.join("\n"))?;
    Ok(own.into_inner() + copies.into_inner().expect("no thread panicked").len())
}

fn run(pack: &Path, wanted: usize, folder: &Path) -> Result<(), String> {
    let stage = pack.join("stage5");
    let mut paths = Vec::new();
    for entry in fs::read_dir(&stage).map_err(|error| format!("{}: {error}", stage.display()))? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().is_some_and(|it| it == "bodies") {
            paths.push(path);
        }
    }
    paths.sort();
    let (mut functions, mut like) = (Vec::new(), None);
    for path in &paths {
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let own = file::read(&bytes).map_err(|bad| format!("{}: {}", path.display(), bad.0))?;
        let plain = own.functions.iter().filter(|it| {
            let code = it.function.as_ref();
            code.is_some_and(|code| code.generics.parameter_count == 0)
        });
        functions.extend(plain.map(|it| it.id.0));
        like = Some(own);
    }
    let like = like.ok_or("the pack has no crates")?;
    let output = folder.join("sample.bodies");
    paths.push(output.clone());
    // Some functions need a large part of the compiler. Parts with such a one are left out.
    const PARTS: usize = 128;
    let (mut chosen, mut size) = (Vec::new(), 0);
    for part in functions.chunks(functions.len().div_ceil(PARTS)) {
        if size >= wanted {
            break;
        }
        let with_part = [&chosen[..], part].concat();
        let own = sample(&like, &with_part);
        fs::write(&output, own).map_err(|error| error.to_string())?;
        let count = count(&paths)?;
        if count <= wanted + wanted / 20 {
            (chosen, size) = (with_part, count);
        }
    }
    let own = sample(&like, &chosen);
    fs::write(&output, own).map_err(|error| error.to_string())?;
    println!(
        "{} functions. To translate them: translate ir sample OUTPUT_FOLDER {}/*.bodies {}",
        count(&paths)?,
        stage.display(),
        output.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [pack, count, folder] = &arguments[..] else {
        eprintln!("usage: sample PACK COUNT FOLDER");
        return ExitCode::from(2);
    };
    let Ok(count) = count.parse() else {
        eprintln!("error: `{count}` isn't a number of functions");
        return ExitCode::from(2);
    };
    match run(Path::new(pack), count, Path::new(folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("error: {problem}");
            ExitCode::FAILURE
        }
    }
}
