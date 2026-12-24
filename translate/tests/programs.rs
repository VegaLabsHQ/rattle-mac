//! `translate programs`: many whole programs go into one folder, whose modules can be linked together.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::bodies::{Repr, declared_type, whole_program, whole_program_with_paths};
use support::build::Builder;
use support::encode::{Code, constant, function, rvalue, term, ty};
use support::{files_in, folder, link};
use translate::target::ALL;

/// The id of the function that each program starts with, as `Fixed::Main` has it.
const MAIN: u64 = 1 << 10;
const MAKE: u64 = 4000 << 10;
const PAIR: u64 = 1000 << 10;

/// A program that gives this number. It takes that from a struct, which another function makes.
fn giving(number: u64) -> Vec<u8> {
    let pair = |it: &mut Builder| it.ty(term::named(PAIR, &[]));
    let mut make = Builder::new(&[], Code::default());
    make.function.result = pair(&mut make);
    let fields = [constant(ty::u64(), 7), constant(ty::u8(), number)];
    let both = make.function.result.clone();
    let made = make.set(both.clone(), rvalue::construct(both, 0, &fields));
    let mut main = Builder::new(&[], ty::u8());
    let both = pair(&mut main);
    let both = main.call(both, function(MAKE, &[]), &[]);
    let own = main.set(ty::u8(), rvalue::extract(both, 0, 1));
    let pair = declared_type(0, &[], &[vec![ty::u64(), ty::u8()]], Repr::default());
    let functions = [(MAIN, main.give(own)), (MAKE, make.give(made))];
    whole_program(&functions, &[(PAIR, pair)])
}

/// Runs `translate programs` on files with these names. Gives the exit code, what it says and the modules.
fn translate(name: &str, programs: &[(&str, Vec<u8>)]) -> (Option<i32>, String, Vec<PathBuf>) {
    translate_with(name, &[], programs)
}

fn translate_with(
    name: &str,
    options: &[&str],
    programs: &[(&str, Vec<u8>)],
) -> (Option<i32>, String, Vec<PathBuf>) {
    let folder = folder(&format!("programs-{name}"));
    let output = folder.join("ir");
    fs::create_dir(&output).unwrap();
    // What is left of earlier programs would be linked with these.
    fs::write(output.join("old.000.ll"), "from an earlier program").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_translate"));
    command.args(["programs", "--threads", "3"]);
    command.args(options).arg(&output);
    for (name, bytes) in programs {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        command.arg(path);
    }
    let result = command.output().unwrap();
    let said = String::from_utf8_lossy(&result.stderr);
    // The paths in it are of this computer.
    let said = said.replace(&format!("{}/", folder.display()), "");
    (result.status.code(), said, files_in(&output))
}

/// The names of these files, without their folder.
fn names(modules: &[PathBuf]) -> Vec<&str> {
    let names = modules.iter().map(|path| path.file_name().unwrap());
    names.map(|name| name.to_str().unwrap()).collect()
}

/// The ids in both programs are the same, and so are the names of all that they have.
#[test]
fn programs_with_the_same_names_in_them_go_into_one_executable() {
    let programs = [("first.mir", giving(3)), ("second-one.mir", giving(5))];
    let (status, said, modules) = translate("both", &programs);
    assert_eq!((status, said.as_str()), (Some(0), ""));
    assert_eq!(names(&modules), ["first.000.ll", "second-one.000.ll"]);
    for level in ["-O1", "-O3"] {
        let executable = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("programs{level}"));
        link("programs.c", &modules, level, &executable);
        let status = Command::new(&executable).status().unwrap();
        assert_eq!(status.code(), Some(3 + 4 * 5), "{level}");
    }
}

/// The function with the id that others start with is another one here.
#[test]
fn a_program_with_paths_starts_with_the_function_that_it_names() {
    const START: u64 = 77 << 10;
    let made = Builder::new(&[], ty::u8()).give(constant(ty::u8(), 9));
    let mut main = Builder::new(&[], ty::u8());
    let result = main.call(ty::u8(), function(MAIN, &[]), &[]);
    let functions = [
        // The names of programs are put before symbols by their `@`, so no path may have another one.
        (MAIN, "app::ma@de", made),
        (START, "app::main", main.give(result)),
    ];
    let whole = whole_program_with_paths(START, &functions, &[]);
    let missing = whole_program_with_paths(START, &functions[1..], &[]);
    // This leaves out the number of declarations and the end of the last function.
    let cut = whole[..whole.len() - 6].to_vec();
    let (status, said, modules) = translate(
        "paths",
        &[("first.mir", giving(3)), ("second-one.mir", whole)],
    );
    assert_eq!((status, said.as_str()), (Some(0), ""));
    let text = support::text_of(&modules);
    assert!(text.contains(".app::ma_de\""), "{text}");
    let executable = Path::new(env!("CARGO_TARGET_TMPDIR")).join("programs-with-paths");
    link("programs.c", &modules, "-O1", &executable);
    let status = Command::new(&executable).status().unwrap();
    assert_eq!(status.code(), Some(3 + 4 * 9));

    let (status, said, _) = translate(
        "paths-refused",
        &[("missing.mir", missing), ("cut.mir", cut)],
    );
    assert_eq!(status, Some(1));
    let is_refused = |start: &str| said.lines().any(|line| line.starts_with(start));
    assert!(is_refused("error: missing.mir: in `app::main`: "), "{said}");
    assert!(is_refused("error: cut.mir: in `app::main`: "), "{said}");
}

#[test]
fn a_program_that_is_refused_has_no_module_and_the_others_have_theirs() {
    let mut other = giving(3);
    other.extend(b"more");
    let mut main = Builder::new(&[], ty::u8());
    let made = main.call(ty::u8(), function(MAKE, &[]), &[]);
    let missing = whole_program(&[(MAIN, main.give(made))], &[]);
    let without = whole_program(&[(MAKE, Builder::new(&[], ty::u8()).done())], &[]);
    let programs = [
        ("a.mir", giving(1)),
        ("long.mir", other),
        ("cut.mir", giving(2)[..90].to_vec()),
        ("crate.mir", b"rattle 0123456789abcdef bodies".to_vec()),
        ("missing.mir", missing),
        ("without.mir", without),
        ("z.mir", giving(4)),
    ];
    let (status, said, modules) = translate("refused", &programs);
    assert_eq!(status, Some(1), "{said}");
    assert_eq!(names(&modules), ["a.000.ll", "z.000.ll"]);
    let lines: Vec<&str> = said.lines().collect();
    let expected = [
        ["error: long.mir: ", "at byte "],
        ["error: cut.mir: ", "at byte "],
        [
            "error: crate.mir: the file isn't a whole program",
            "at byte 8",
        ],
        ["error: missing.mir: in `1024`: ", "no body is given for"],
        ["error: without.mir: ", "no `main` that starts the program"],
    ];
    assert_eq!(lines.len(), expected.len(), "{said}");
    for (line, [start, part]) in lines.iter().zip(expected) {
        assert!(line.starts_with(start) && line.contains(part), "{said}");
    }
}

#[test]
fn functions_keep_their_frames_if_that_is_asked_for() {
    let programs = [("a.mir", giving(1))];
    for (name, options, count) in [("no-frames", &[][..], 0), ("frames", &["--keep-frames"], 4)] {
        let (status, said, modules) = translate_with(name, options, &programs);
        assert_eq!((status, said.as_str()), (Some(0), ""), "{name}");
        // The two of the program, the one that starts it, and the one that tables have for methods that are too deep.
        let text = support::text_of(&modules);
        let kept = text.matches("\"disable-tail-calls\"=\"true\"").count();
        assert_eq!(kept, count, "{text}");
    }
    let (status, said, _) = translate_with("lines", &["--no-debug-info"], &programs);
    let expected = "error: `translate programs` only has the options `--target`, `--threads` and `--keep-frames`\n";
    assert_eq!((status, said.as_str()), (Some(2), expected));
}

#[test]
fn all_programs_are_for_the_target_that_is_asked_for() {
    let programs = [("a.mir", giving(1)), ("b.mir", giving(2))];
    for target in ALL {
        let name = format!("target-{}", target.name);
        let (status, said, modules) = translate_with(&name, &["--target", target.name], &programs);
        assert_eq!((status, said.as_str()), (Some(0), ""), "{name}");
        assert_eq!(modules.len(), 2);
        let text = support::text_of(&modules);
        let head = format!("target triple = \"{}\"\n", target.triple);
        assert_eq!(text.matches(&head).count(), 2, "{text}");
    }
}

/// The names become parts of symbols and of the names of files.
#[test]
fn the_names_of_programs_must_fit_and_differ() {
    let (status, said, modules) =
        translate("space", &[("a.mir", giving(1)), ("a b.mir", giving(2))]);
    let expected = "error: a b.mir: no program can have this name\n";
    assert_eq!((status, said.as_str()), (Some(1), expected));
    assert_eq!(names(&modules), ["old.000.ll"]);
    // Most disks take these for the same.
    let (status, said, _) = translate(
        "case",
        &[("one/a.mir", giving(1)), ("two/A.mir", giving(2))],
    );
    let expected = "error: two/A.mir: another program has this name\n";
    assert_eq!((status, said.as_str()), (Some(1), expected));
}

#[test]
fn a_file_of_a_crate_is_no_whole_program_and_the_other_way_around() {
    let (output, folder) = support::translate("programs-as-crate", "app", &[giving(1)]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("`translate programs` takes it"), "{said}");
    assert_eq!(files_in(&folder), Vec::<PathBuf>::new());
}
