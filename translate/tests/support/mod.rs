//! What the tests share: writing programs by hand, and translating, compiling and running them.

#![allow(dead_code)]

pub mod batch;
pub mod bodies;
pub mod build;
pub mod cases;
pub mod encode;
pub mod forms;
pub mod ir;
pub mod shapes;
pub mod two;
pub mod wide;

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::thread;
use translate::modules::Module;
use translate::{Sources, Variadics};

/// An empty folder for one test.
pub fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir_all(&path).unwrap();
    path
}

/// Runs `translate ir` on these files, and gives what it did and the folder that it wrote to.
pub fn translate(name: &str, crate_name: &str, files: &[Vec<u8>]) -> (Output, PathBuf) {
    translate_with(name, &[], crate_name, files)
}

/// The same with these options.
pub fn translate_with(
    name: &str,
    options: &[&str],
    crate_name: &str,
    files: &[Vec<u8>],
) -> (Output, PathBuf) {
    let folder = folder(name);
    let output = folder.join("ir");
    // What is left from an earlier program must not stay beside this one's.
    fs::create_dir(&output).unwrap();
    fs::write(output.join("000.ll"), "from an earlier program").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_translate"));
    command.arg("ir").args(options).arg(crate_name).arg(&output);
    command.args(write_files(&folder, files));
    (command.output().unwrap(), output)
}

/// The modules of a program that is translated with no complaint.
pub fn modules(name: &str, crate_name: &str, files: &[Vec<u8>]) -> Vec<PathBuf> {
    modules_with(name, &[], crate_name, files)
}

/// The modules of the program with all cases, and of the one with all operations, translated with these options.
pub fn all_modules(name: &str, options: &[&str]) -> Vec<PathBuf> {
    let cases = cases::all_cases().own.file();
    let mut modules = modules_with(&format!("{name}-cases"), options, "cases", &[cases]);
    modules.extend(wide_modules(name, options));
    modules
}

/// The modules of the second of those, which calls nothing of C.
pub fn wide_modules(name: &str, options: &[&str]) -> Vec<PathBuf> {
    let (wide, count) = wide::crate_of_all();
    assert!(count > 3000, "only {count} functions");
    modules_with(&format!("{name}-wide"), options, "wide", &[wide.file()])
}

fn modules_with(name: &str, options: &[&str], crate_name: &str, files: &[Vec<u8>]) -> Vec<PathBuf> {
    let (output, folder) = translate_with(name, options, crate_name, files);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && said.is_empty(),
        "{name} was refused:\n{said}"
    );
    files_in(&folder)
}

/// Writes these files to a folder, as those of crates.
pub fn write_files(folder: &Path, files: &[Vec<u8>]) -> Vec<PathBuf> {
    let write = |(index, bytes): (usize, &Vec<u8>)| {
        let path = folder.join(format!("{index}.bodies"));
        fs::write(&path, bytes).unwrap();
        path
    };
    files.iter().enumerate().map(write).collect()
}

/// What the library makes of a program on this many threads: its modules by their names, or what is wrong.
pub fn split(
    name: &str,
    crate_name: &str,
    files: &[Vec<u8>],
    threads: usize,
) -> Result<BTreeMap<String, Module>, Vec<String>> {
    let paths = write_files(&folder(name), files);
    let all = Mutex::new(BTreeMap::new());
    let threads = NonZeroUsize::new(threads).unwrap();
    let sources = Sources {
        target: &translate::target::AARCH64_MACOS,
        crate_name,
        is_library: false,
        paths: &paths,
        variadics: &Variadics::new(),
        has_debug_info: true,
        sanitizer: None,
        keeps_frames: false,
    };
    translate::translate(sources, threads, |module| {
        let name = module.name.clone();
        let other = all.lock().unwrap().insert(name, module);
        assert!(other.is_none(), "two modules have one name");
        Ok(())
    })?;
    Ok(all.into_inner().unwrap())
}

/// The files of a folder, in order.
pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    files
}

/// The text of all these modules.
pub fn text_of(modules: &[PathBuf]) -> String {
    modules
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect()
}

/// The folder of the pinned copy of Apple's tools.
fn apple_tools() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    home.join(".vega/toolchains/apple-clang-2100.1.1.101")
}

/// The pinned copy of Apple's clang, with the flags that every module gets.
pub fn apple_clang() -> Command {
    let own = apple_tools();
    let mut command = Command::new(own.join("tc/usr/bin/clang"));
    command.arg("-isysroot").arg(own.join("sdk"));
    command.args([
        "-mmacosx-version-min=14.4",
        "-ffp-contract=off",
        "-Wno-override-module",
    ]);
    command
}

/// The second compiler, which only gives its opinion of the IR.
pub fn llvm_clang() -> Command {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let mut command = Command::new(home.join(".cache/vega/llvm-23.1.1/bin/clang"));
    command.args([
        "-mmacosx-version-min=14.4",
        "-ffp-contract=off",
        "-Wno-override-module",
    ]);
    command
}

/// Runs a compiler, which must neither fail nor warn.
pub fn compile(command: &mut Command) {
    let output = command.output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && said.is_empty(),
        "{command:?} said:\n{said}"
    );
}

/// A compiler with the flags that every module gets.
pub type Clang = fn() -> Command;

/// Compiles these modules, and gives their objects, which go to a new folder.
pub fn objects(
    folder: &Path,
    modules: &[PathBuf],
    clang: impl Fn() -> Command + Sync,
    level: &str,
) -> Vec<PathBuf> {
    const AT_ONCE: usize = 8;
    fs::create_dir_all(folder).unwrap();
    let object = |number: usize| folder.join(format!("{number}.o"));
    let next = AtomicUsize::new(0);
    let compile_some = || {
        loop {
            let number = next.fetch_add(1, Relaxed);
            let Some(module) = modules.get(number) else {
                break;
            };
            let mut command = clang();
            command.args([level, "-Wall", "-Wextra", "-c", "-o"]);
            compile(command.arg(object(number)).arg(module));
        }
    };
    thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(compile_some);
        }
    });
    (0..modules.len()).map(object).collect()
}

/// Links a program's modules or objects with a harness of this folder, which starts it in place of the runtime.
pub fn link(harness: &str, parts: &[PathBuf], level: &str, executable: &Path) {
    let harness = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/support")
        .join(harness);
    let linker = format!("-fuse-ld={}", apple_tools().join("tc/usr/bin/ld").display());
    let mut command = apple_clang();
    command
        .args([&linker, level, "-Wall", "-o"])
        .arg(executable)
        .arg(harness)
        .args(parts);
    compile(&mut command);
}
