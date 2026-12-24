//! Programs that check their own accesses of memory. The compiler is a shell script, and gives MIR that was written by hand. The
//! runtime, the sanitizers and `atos` are the real ones. `probes/sanitize` has programs in Rattle.

mod support;

use std::fs;
use std::path::Path;
use support::bodies::{Crate, Function};
use support::build::Builder;
use support::encode::{
    Code, SEQ_CST, WRAPPING, binary, constant, copy, function, initial, intrinsic, place, rvalue,
    statement, ty, unit,
};
use support::{Fake, crate_value, errors_of, linked_manifest, object, paths_in, write};
use vrc::json::Value;
use vrc::runtime;
use vrc::sanitize::{HEAP_SOURCES, OPTIONS};

/// How a program ends that a sanitizer has found something wrong in.
const REPORTED: i32 = 66;

/// Keeps a function from becoming a part of what calls it, so that a report has its name.
fn apart(mut own: Function) -> Function {
    own.hints = [false, true, false];
    own
}

/// The MIR of a program that writes this far into a block of 8 bytes.
fn writes_at(offset: u64) -> Vec<u8> {
    let mut own = Crate::new("app");
    let malloc = own.import("malloc", &[ty::u64()], ty::raw());
    let mut it = Builder::new(&[ty::raw(), ty::isize()], ty::unit());
    let next = rvalue::intrinsic(intrinsic::offset(), &[copy(0), copy(1)]);
    let at = it.set(ty::raw(), next);
    it.add(statement::store(
        place(at, ty::u8(), &[]),
        constant(ty::u8(), 1),
    ));
    let write = own.function("write_one", apart(it.give(unit())));
    let mut it = Builder::new(&[], ty::u8());
    let block = it.call(ty::raw(), function(malloc, &[]), &[constant(ty::u64(), 8)]);
    let operands = [block, constant(ty::isize(), offset)];
    it.call(ty::unit(), function(write, &[]), &operands);
    own.function("main", it.done());
    own.file()
}

/// The MIR of a program in which two threads add to one number, each with the function `add_one`. The first one waits until the
/// other has ended.
fn adds_twice(is_atomic: bool) -> Vec<u8> {
    let mut own = Crate::new("app");
    let mut number =
        |name: &str| own.statics(name, &[], ty::u32(), initial::scalar(ty::u32(), 0), true);
    let (count, ended) = (number("COUNT"), number("ENDED"));
    let one = || constant(ty::u32(), 1);
    let atomic = |code: Code, operands: &[Code]| rvalue::intrinsic(code, operands);

    let mut it = Builder::new(&[], ty::unit());
    let at = it.set(ty::raw(), rvalue::static_pointer(count));
    if is_atomic {
        let add = intrinsic::fetch(binary::add(WRAPPING), SEQ_CST, ty::u32());
        it.set(ty::u32(), atomic(add, &[at, one()]));
    } else {
        let old = it.set(ty::u32(), rvalue::load(place(at.clone(), ty::u32(), &[])));
        let sum = rvalue::binary(binary::add(WRAPPING), ty::u32(), old, one());
        let sum = it.set(ty::u32(), sum);
        it.add(statement::store(place(at, ty::u32(), &[]), sum));
    }
    let add_one = own.function("add_one", apart(it.give(unit())));

    let mut it = Builder::new(&[ty::raw()], ty::unit());
    it.call(ty::unit(), function(add_one, &[]), &[]);
    let at = it.set(ty::raw(), rvalue::static_pointer(ended));
    let end = intrinsic::atomic_store(SEQ_CST, ty::u32());
    it.set(ty::unit(), atomic(end, &[at, one()]));
    let other = own.function("other_thread", apart(it.give(unit())));

    let mut it = Builder::new(&[], ty::u8());
    let entry = it.set(ty::raw(), rvalue::function_pointer(function(other, &[])));
    let nothing = it.set(ty::raw(), rvalue::static_pointer(ended));
    let spawn = support::encode::node(23, &[]);
    it.set(
        ty::boolean(),
        atomic(spawn, &[entry, nothing.clone(), constant(ty::usize(), 0)]),
    );
    it.call(ty::unit(), function(add_one, &[]), &[]);
    let (seen, has_ended) = (it.variable(ty::u32()), it.variable(ty::boolean()));
    let look = intrinsic::atomic_load(SEQ_CST, ty::u32());
    it.add(statement::block(&[statement::repeat(&[
        statement::assign(seen, atomic(look, &[nothing])),
        statement::assign(
            has_ended,
            rvalue::binary(binary::equal(), ty::u32(), copy(seen), one()),
        ),
        statement::cond(copy(has_ended), &[statement::exit(1)], &[]),
        statement::exit(0),
    ])]));
    own.function("main", it.done());
    own.file()
}

fn program(name: &str, app: Vec<u8>) -> Fake {
    let fake = Fake::new(name, &[("app", &["core"])]);
    fake.compile_runtime("start.c");
    write(&fake.sources("app").join("app.bodies"), app);
    fake
}

/// Runs the program with a sanitizer, and gives how it ended and what it wrote.
fn run(fake: &Fake, options: &[&str]) -> (Option<i32>, String) {
    let output = fake.vrc(&[&["run"], options].concat());
    (output.status.code(), errors_of(&output))
}

/// The lines of the stack that follows this in a report.
fn stack_after<'a>(report: &'a str, start: &str) -> Vec<&'a str> {
    let (_, after) = report
        .split_once(start)
        .unwrap_or_else(|| panic!("no `{start}` in {report}"));
    let lines = after.lines().skip(1);
    lines
        .take_while(|line| line.trim_start().starts_with('#'))
        .collect()
}

#[test]
fn a_write_past_a_block_is_reported_with_the_functions() {
    let fake = program("sanitize-address", writes_at(8));
    for level in [&[][..], &["--release"]] {
        let (code, said) = run(&fake, &[level, &["--sanitize", "address"]].concat());
        assert_eq!(code, Some(REPORTED), "{said}");
        assert!(
            said.contains("ERROR: AddressSanitizer: heap-buffer-overflow on "),
            "{said}"
        );
        assert!(
            said.contains("\nSUMMARY: AddressSanitizer: heap-buffer-overflow in app::write_one ("),
            "{said}"
        );
        let stack = stack_after(&said, "WRITE of size 1 at ");
        assert!(stack[0].contains(" in app::write_one ("), "{said}");
        assert!(
            stack[1].contains(" in app::main (") || stack[1].contains(" in rattle_main ("),
            "{said}"
        );
        let stack = stack_after(&said, "allocated by thread ");
        assert!(
            stack.iter().any(|line| line.contains(" in main (")),
            "{said}"
        );
    }
}

#[test]
fn threads_that_race_are_reported_with_the_functions() {
    let fake = program("sanitize-thread", adds_twice(false));
    for level in [&[][..], &["--release"]] {
        let (code, said) = run(&fake, &[level, &["--sanitize", "thread"]].concat());
        assert_eq!(code, Some(REPORTED), "{said}");
        assert!(
            said.contains("WARNING: ThreadSanitizer: data race "),
            "{said}"
        );
        assert!(
            said.contains("\nSUMMARY: ThreadSanitizer: data race in app::add_one ("),
            "{said}"
        );
        // One of the accesses is of the main thread, and the other of the one that it has started.
        let first = stack_after(&said, " of size 4 at ");
        assert!(first[0].contains(" app::add_one ("), "{said}");
        let both = said.matches(" app::add_one (app:arm64+").count();
        assert_eq!(both, 2, "{said}");
        assert!(said.contains(" app::other_thread ("), "{said}");
    }
}

#[test]
fn a_right_program_is_not_reported() {
    for (name, app, sanitizer) in [
        ("sanitize-inside", writes_at(7), "address"),
        ("sanitize-atomic", adds_twice(true), "thread"),
    ] {
        let fake = program(name, app);
        let (code, said) = run(&fake, &["--sanitize", sanitizer]);
        assert_eq!(code, Some(0), "{said}");
        assert_eq!(said.lines().count(), 1, "only that it was built: {said}");
    }
}

#[test]
fn such_a_program_has_another_heap_runtime_and_place() {
    let fake = program("sanitize-parts", writes_at(8));
    assert_eq!(run(&fake, &[]).0, Some(0), "nothing checks a usual program");
    fake.forget();
    run(&fake, &["--sanitize", "address"]);
    assert_eq!(fake.started(), ["bodies heap", "interface heap"]);
    let words = fake.words("bodies", "heap");
    for library in ["core", "os", "access"] {
        assert!(
            words.contains(&format!("/library/{library}.interface")),
            "{words}"
        );
    }
    let programs = fake.folder.join("program/build");
    assert_eq!(
        paths_in(&programs),
        ["dev", "dev-address"].map(|name| programs.join(name))
    );
    fake.forget();
    run(&fake, &["--sanitize", "address"]);
    assert!(fake.started().is_empty(), "all is in the store");
}

#[test]
fn the_functions_of_c_files_are_checked_too() {
    const SOURCE: &str = "\
#include <stdlib.h>
__attribute__((noinline)) static void write_far(volatile char *block) { block[9] = 1; }
void *malloc_and_write(size_t size) { char *block = malloc(size); write_far(block); return block; }
";
    let mut own = Crate::new("app");
    let import = own.import("malloc_and_write", &[ty::u64()], ty::raw());
    let mut it = Builder::new(&[], ty::u8());
    it.call(ty::raw(), function(import, &[]), &[constant(ty::u64(), 4)]);
    own.function("main", it.done());
    let fake = program("sanitize-c", own.file());
    write(&fake.folder.join("program/far.c"), SOURCE);
    let nothing = || Value::List(Vec::new());
    let link = object(vec![
        ("c", Value::List(vec![Value::Text("far.c".into())])),
        ("frameworks", nothing()),
        ("archives", nothing()),
        ("bundle", Value::Null),
    ]);
    let crates = [crate_value("app", &["core"], &[])];
    write(&fake.manifest(), linked_manifest("app", &crates, link));
    let (code, said) = run(&fake, &["--sanitize", "address"]);
    assert_eq!(code, Some(REPORTED), "{said}");
    assert!(
        stack_after(&said, "WRITE of size 1 at ")[0].contains(" in write_far ("),
        "{said}"
    );
}

/// The paths of the files in a folder and those in it, from there.
fn files_in(folder: &Path, before: &str) -> Vec<String> {
    let mut files = Vec::new();
    for path in paths_in(folder) {
        let name = format!("{before}{}", path.file_name().unwrap().to_str().unwrap());
        if path.is_dir() {
            files.extend(files_in(&path, &format!("{name}/")));
        } else {
            files.push(name);
        }
    }
    files.sort();
    files
}

/// A file that is missing from one of the lists would be missing only from programs that check themselves.
#[test]
fn no_file_of_the_runtime_or_the_heap_is_left_out() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sorted = |parts: &[(&str, &str)]| {
        let mut names: Vec<String> = parts.iter().map(|(name, _)| name.to_string()).collect();
        names.sort();
        names
    };
    let mut files = files_in(&own.join("../runtime"), "");
    let is_part =
        |name: &str| !name.contains('/') && !name.ends_with(".ts") && !name.ends_with(".md");
    files.retain(|name| is_part(name));
    assert_eq!(sorted(&runtime::for_program()), files);
    // The `main` is that of whoever uses a library.
    files.retain(|name| name != "start.c");
    assert_eq!(sorted(&runtime::for_library()), files);
    let (name, text) = OPTIONS;
    let parts = own.join("parts");
    assert_eq!(fs::read_to_string(parts.join(name)).unwrap(), text);
    assert_eq!(sorted(&HEAP_SOURCES), files_in(&own.join("parts/heap"), ""));
    for (name, text) in HEAP_SOURCES {
        assert_eq!(
            fs::read_to_string(own.join("parts/heap").join(name)).unwrap(),
            text
        );
    }
}
