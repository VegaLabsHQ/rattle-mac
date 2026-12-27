//! The file of a program that `verdict` has checked: it gives the program that the files of its crates give, it is compared with
//! those, and any change of it is refused.

mod support;

use std::collections::BTreeSet;
use support::bodies::{Crate, Crossing, checked_program, hints, runs, with_checksum};
use support::build::Builder;
use support::cases::all_cases;
use support::encode::{constant, function, id, initial, term, ty};
use support::split;
use support::two::{Numbers, library, program};
use support::wide::crate_of_all;
use translate::file::verdict::{Comparison, compare, crossings};

/// The files of some crates as an ordinary build has them.
fn files(crates: &[Crate]) -> Vec<Vec<u8>> {
    crates.iter().map(Crate::file).collect()
}

/// The checked program of these crates, with the hints of an ordinary build.
fn checked(crates: &[Crate]) -> Vec<u8> {
    checked_program(crates, &runs(&hints(crates)))
}

/// A line without its mark for debuggers, which is a number that differs in each module.
fn unmarked(line: &str) -> String {
    let (code, rest) = line.split_once("!dbg !").unwrap_or((line, ""));
    let rest = rest.trim_start_matches(|it: char| it.is_ascii_digit());
    format!("{}{rest}", code.trim_end_matches([',', ' ']))
}

/// The functions and variables that the modules of a program define, whatever modules those are.
fn definitions(name: &str, start: &str, files: &[Vec<u8>]) -> BTreeSet<String> {
    let modules = split(&format!("checked-{name}"), start, files, 2).unwrap();
    let mut found = BTreeSet::new();
    for module in modules.values() {
        let mut lines = module.text.lines();
        while let Some(line) = lines.next() {
            if line.starts_with("define ") {
                let rest = lines.by_ref().take_while(|line| *line != "}");
                let whole: Vec<String> = [line].into_iter().chain(rest).map(unmarked).collect();
                found.insert(whole.join("\n"));
            } else if line.starts_with('@') && !line.contains(" external ") {
                found.insert(line.to_string());
            }
        }
    }
    found
}

/// Why a file can't be read.
fn refusal(file: &[u8]) -> String {
    match translate::file::read(file) {
        Ok(_) => panic!("the file was read"),
        Err(bad) => bad.0,
    }
}

/// A crate whose `main` calls a function with these attributes and gives this number.
fn small(name: &str, marks: [bool; 3], number: u128) -> Crate {
    let mut own = Crate::new(name);
    let mut other = Builder::new(&[], ty::u8()).give(constant(ty::u8(), 7));
    other.hints = marks;
    let other = own.function("other", other);
    let mut main = Builder::new(&[], ty::u8());
    main.call(ty::u8(), function(other, &[]), &[]);
    own.function("main", main.give(constant(ty::u8(), number as u64)));
    own.statics(
        "kept",
        &[],
        ty::u8(),
        initial::scalar(ty::u8(), number),
        false,
    );
    own
}

#[test]
fn a_checked_program_of_one_crate_gives_the_same_modules() {
    for (start, own) in [("cases", all_cases().own), ("wide", crate_of_all().0)] {
        let crates = [own];
        let built = split("checked-built", start, &files(&crates), 2).unwrap();
        let from_checked = split("checked-one", start, &[checked(&crates)], 2).unwrap();
        assert!(!built.is_empty());
        assert!(built.keys().eq(from_checked.keys()), "{start}");
        let is_same = |(a, b): (&translate::modules::Module, _)| a.text == b;
        let texts = from_checked.values().map(|module| module.text.as_str());
        assert!(built.values().zip(texts).all(is_same), "{start}");
    }
}

#[test]
fn a_checked_program_of_two_crates_has_the_same_definitions() {
    let crates = [program(), library(&Numbers::default())];
    let built = definitions("two-built", "program", &files(&crates));
    let from_checked = definitions("two", "program", &[checked(&crates)]);
    assert!(built.len() > 2);
    assert_eq!(built, from_checked);
}

#[test]
fn only_the_hints_say_what_is_inline_or_cold() {
    let attributes = |hints: &[u8]| {
        let file = checked_program(&[small("app", [false; 3], 1)], &runs(hints));
        definitions("hints", "app", &[file])
            .into_iter()
            .find(|text| text.lines().next().unwrap().contains("app::other\"("))
            .unwrap()
    };
    let hinted = |marks| attributes(&hints(&[Crate::new("other"), small("app", marks, 1)]));
    let without = attributes(&hints(&[]));
    assert_eq!(without, hinted([false; 3]));
    let marks = [" inlinehint", " noinline", " cold"];
    assert!(marks.iter().all(|mark| !without.contains(mark)));
    assert!(hinted([true, false, false]).contains(" inlinehint"));
    assert!(hinted([false, true, false]).contains(" noinline"));
    assert!(hinted([false, false, true]).contains(" cold"));
}

#[test]
fn the_checked_mir_is_translated_and_not_that_of_the_hints() {
    let file = checked_program(
        &[small("app", [false; 3], 5)],
        &runs(&hints(&[small("app", [false; 3], 6)])),
    );
    let own = definitions("not-hints", "app", &[file]);
    assert_eq!(
        own,
        definitions(
            "not-hints-built",
            "app",
            &[small("app", [false; 3], 5).file()]
        )
    );
    assert_ne!(
        own,
        definitions(
            "not-hints-other",
            "app",
            &[small("app", [false; 3], 6).file()]
        )
    );
}

#[test]
fn each_byte_of_the_file_counts() {
    let file = checked(&[small("app", [true, false, true], 9)]);
    assert!(translate::file::read(&file).is_ok());
    assert!(file.len() > 300);
    for at in 0..file.len() {
        for bit in 0..8 {
            let mut changed = file.clone();
            changed[at] ^= 1 << bit;
            let said = refusal(&changed);
            assert!(
                said.contains("it changed since it was written"),
                "{at}: {said}"
            );
            assert!(compare(&changed).is_err());
        }
        assert!(translate::file::read(&file[..at]).is_err(), "{at}");
    }
    let longer = [file.as_slice(), &[0]].concat();
    assert!(translate::file::read(&longer).is_err());
}

#[test]
fn a_file_with_a_right_checksum_is_still_checked() {
    let crates = [small("app", [false; 3], 9)];
    let whole = checked(&crates);
    let contents = &whole[..whole.len() - 8];
    let refused = |contents: &[u8]| refusal(&with_checksum(contents.to_vec()));
    assert!(refused(&[contents, &[0]].concat()).contains("1 bytes are left over"));

    // The id of `main` is after the limit on types.
    let mut other = contents.to_vec();
    other[4..12].copy_from_slice(&id("app::other").to_le_bytes());
    assert!(refused(&other).contains("which is no crate's `main`"));
    other[4..12].copy_from_slice(&1u64.to_le_bytes());
    assert!(refused(&other).contains("which is no crate's `main`"));

    let with_runs = |runs: &[u8]| refusal(&checked_program(&crates, runs));
    let own = hints(&crates);
    let mut damaged = own.clone();
    damaged[20] ^= 1;
    assert!(with_runs(&runs(&damaged)).contains("the hints of the file changed"));
    let mut many = vec![1];
    many.extend(0u64.to_le_bytes());
    many.extend((1u64 << 40).to_le_bytes());
    assert!(with_runs(&many).contains("bytes of hints"));
    let longer = with_checksum([&own[..own.len() - 8], &[0]].concat());
    assert!(with_runs(&runs(&longer)).contains("1 bytes are left over"));
}

#[test]
fn a_file_says_which_functions_have_a_record_of_how_they_cross_to_c() {
    let mut library = Crate::new("system");
    library.import("getpid", &[], ty::u8());
    library.import("getppid", &[], ty::u8());
    let mut calls = Crate::new("app");
    let mut main = Builder::new(&[], ty::u8());
    let number = main.call(ty::u8(), function(id("getpid"), &[]), &[]);
    calls.function("main", main.give(number));
    let file = checked(&[calls, library.clone()]);
    let all = definitions("records-import", "app", std::slice::from_ref(&file));
    assert!(all.iter().any(|text| text.contains("@getpid()")), "{all:?}");
    assert_eq!(crossings(&file).unwrap(), ["getpid", "getppid"]);

    // One of the source, for a function that the theorem is about. The crate has no other static, or some.
    let forge = |to: &mut Crate, path: &str| {
        let mut crossing = Crossing::import(path, &[], ty::u8());
        crossing.symbol = Some("getpid".into());
        let record = crossing.record();
        let (_, function) = path.split_once("::").unwrap();
        to.statics(
            &format!("{function}::extern-crossing"),
            &[term::array(ty::u8(), record.len() as u64)],
            ty::term(0),
            initial::string(ty::term(0), &record),
            false,
        );
    };
    let own = small("app", [false; 3], 9);
    let mut among_others = own.clone();
    forge(&mut among_others, "app::other");
    let mut alone = Crate::new("low");
    alone.function(
        "main",
        Builder::new(&[], ty::u8()).give(constant(ty::u8(), 0)),
    );
    forge(&mut alone, "low::main");
    // Of a function that the program doesn't have, so no call gets it
    let mut of_none = own.clone();
    forge(&mut of_none, "app::none");
    for (crates, expected) in [
        (&[own.clone()][..], &[][..]),
        (&[among_others.clone()], &["app::other"]),
        (&[alone.clone()], &["low::main"]),
        (&[own.clone(), alone.clone()], &["low::main"]),
        (&[among_others, own], &["app::other"]),
        (&[of_none], &[]),
        (&[alone, library], &["low::main", "getpid", "getppid"]),
    ] {
        assert_eq!(crossings(&checked(crates)).unwrap(), expected);
    }
}

#[test]
fn a_program_is_compared_with_the_build_that_gave_the_hints() {
    let compared = |built: &[Crate]| {
        let file = checked_program(&[small("app", [false; 3], 9)], &runs(&hints(built)));
        compare(&file).unwrap()
    };
    let all = |same, different: &[&str], missing: &[&str]| Comparison {
        same,
        different: different.iter().map(|it| it.to_string()).collect(),
        missing: missing.iter().map(|it| it.to_string()).collect(),
    };
    // Attributes are no MIR.
    let more = Crate::new("more");
    assert_eq!(
        compared(&[more.clone(), small("app", [true; 3], 9)]),
        all(3, &[], &[])
    );
    assert_eq!(
        compared(&[small("app", [false; 3], 8)]),
        all(1, &["app::main", "app::kept"], &[])
    );
    assert_eq!(
        compared(&[more]),
        all(0, &[], &["app::other", "app::main", "app::kept"])
    );
}

#[test]
fn a_checked_program_is_whole_by_itself() {
    let own = small("app", [false; 3], 9);
    let files = [
        checked(std::slice::from_ref(&own)),
        Crate::new("more").file(),
    ];
    let Err(problems) = split("checked-more", "app", &files, 1) else {
        panic!("a checked program was put together with a crate");
    };
    assert!(
        problems[0].contains("different compilers wrote them"),
        "{problems:?}"
    );
    let Err(problems) = split("checked-name", "more", &files[..1], 1) else {
        panic!("a program was translated under another name");
    };
    assert!(
        problems[0].contains("the crate `more` has no `main`"),
        "{problems:?}"
    );
}
