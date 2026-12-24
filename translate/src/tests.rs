//! What happens if a thread can't be started. The failure is made up, so that no test needs more than a few.

#[allow(dead_code)]
#[path = "../tests/support/bodies.rs"]
mod bodies;
#[allow(dead_code)]
#[path = "../tests/support/build.rs"]
mod build;
#[allow(dead_code)]
#[path = "../tests/support/encode.rs"]
mod encode;

use crate::shared::{Threads, on_threads};
use crate::{Sources, Variadics, ir_on};
use bodies::Crate;
use build::Builder;
use encode::{function, ty};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs, io};

const THREADS: usize = 4;

/// Allows each thread but the one with this number.
fn all_but<const NUMBER: usize>(number: usize) -> io::Result<()> {
    if number == NUMBER {
        return Err(io::Error::other("this one is not allowed"));
    }
    Ok(())
}

#[test]
fn no_thread_runs_if_one_can_not_start() {
    let runs = |may_start: fn(usize) -> io::Result<()>| {
        let count = AtomicUsize::new(0);
        let result = on_threads(Threads::if_allowed(THREADS, may_start), |number| {
            count.fetch_add(1, Ordering::Relaxed);
            number
        });
        // Every thread that was started has ended by now.
        let result = result.map_err(|error| error.to_string());
        (result, count.into_inner())
    };
    assert_eq!(runs(all_but::<THREADS>), (Ok(vec![0, 1, 2, 3]), THREADS));
    for may_start in [all_but::<0>, all_but::<1>, all_but::<3>] {
        assert_eq!(runs(may_start), (Err("this one is not allowed".into()), 0));
    }
}

/// With one file, the threads that are to translate the program are the first of which there is more than one.
/// With four, those that read them are.
#[test]
fn a_program_is_refused_if_a_thread_can_not_start() {
    for count in [1, THREADS] {
        let folder =
            env::temp_dir().join(format!("translate-threads-{}-{count}", std::process::id()));
        let output = folder.join("ir");
        fs::create_dir_all(&output).unwrap();
        let mut main = Builder::new(&[], ty::u8());
        let mut crates = Vec::new();
        for number in 1..count {
            let mut own = Crate::new(&format!("other{number}"));
            let helper = own.function("helper", Builder::new(&[], ty::u8()).done());
            main.call(ty::u8(), function(helper, &[]), &[]);
            crates.push(own);
        }
        let mut own = Crate::new("app");
        own.function("main", main.done());
        crates.push(own);
        let write = |own: &Crate| {
            let path = folder.join(format!("{}.bodies", own.name));
            fs::write(&path, own.file()).unwrap();
            path
        };
        let paths: Vec<PathBuf> = crates.iter().map(write).collect();
        let translate = |may_start: fn(usize) -> io::Result<()>| {
            let sources = Sources {
                target: &crate::target::AARCH64_MACOS,
                is_library: false,
                crate_name: "app",
                paths: &paths,
                variadics: &Variadics::new(),
                has_debug_info: true,
                sanitizer: None,
                keeps_frames: false,
            };
            let result = ir_on(sources, &output, Threads::if_allowed(THREADS, may_start));
            (result, fs::read_dir(&output).unwrap().count())
        };

        assert_eq!(translate(all_but::<THREADS>), (Ok(()), count));
        // The modules of the last translation go too.
        let expected = vec!["no thread can be started: this one is not allowed".to_string()];
        assert_eq!(translate(all_but::<3>), (Err(expected), 0));
        fs::remove_dir_all(&folder).unwrap();
    }
}
