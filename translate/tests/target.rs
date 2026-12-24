//! What the IR has for each platform, and that compilers for them take it.

mod support;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use support::bodies::{Crate, Crossing};
use support::build::Builder;
use support::encode::{constant, copy, function, indirect_c, rvalue, ty, unit};
use support::{
    Clang, all_modules, apple_clang, files_in, folder, llvm_clang, objects, text_of,
    translate_with, wide_modules,
};
use translate::target::{ALL, CRules, Target};

/// The modules of the program with all operations for this target, and of the one with all cases if that can call C there.
fn modules_for(test: &str, target: &Target) -> Vec<PathBuf> {
    let modules = if is_apple(target) {
        all_modules
    } else {
        wide_modules
    };
    let name = format!("target-{test}-{}", target.name);
    modules(&name, &["--target", target.name])
}

fn is_apple(target: &Target) -> bool {
    target.c_rules == CRules::AppleArm64
}

fn is_arm(target: &Target) -> bool {
    target.name.starts_with("aarch64-")
}

#[test]
fn each_target_has_only_what_is_its_own() {
    for target in ALL {
        let text = text_of(&modules_for("own", target));
        let heads: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("target "))
            .collect();
        let head = format!("target triple = \"{}\"", target.triple);
        assert!(heads.len() > 2 && heads.iter().all(|line| *line == head));

        // Android and Windows have computers with pages of 4 KiB. A larger step could miss the guard below a stack there.
        let page = if is_apple(target) { 16384 } else { 4096 };
        assert_eq!(target.page_size, page, "{}", target.name);
        let own = format!(
            "\"target-cpu\"=\"{}\" \"probe-stack\"=\"inline-asm\" \"stack-probe-size\"=\"{}\"",
            target.processor, target.page_size
        );
        let mut definitions = text.lines().filter(|line| line.starts_with("define "));
        assert!(
            definitions.all(|line| line.contains(&own)),
            "{}",
            target.name
        );

        let has = |part: &str| text.contains(part);
        let name = target.name;
        assert_eq!(has("apple"), is_apple(target), "{name}");
        // These are of the case that waits, and of the one that looks bytes up.
        assert_eq!(has("asm sideeffect \"isb sy\""), is_arm(target), "{name}");
        assert_eq!(has("asm sideeffect \"pause\""), !is_arm(target), "{name}");
        assert_eq!(
            has("@llvm.aarch64.neon.tbl1.v16i8"),
            is_arm(target),
            "{name}"
        );
        for part in ["aarch64", "arm64", "neon"] {
            assert!(!has(part) || is_arm(target), "{name} has `{part}`");
        }
    }
}

/// The clang that `vrc` uses, and the second one, for a target that the caller names. The flag for the version of macOS that they
/// have for all else would be about another one, and so would an SDK in the environment, where `python3` of macOS puts one.
fn plain(clang: Clang) -> Command {
    let mut command = Command::new(clang().get_program());
    command.env_clear();
    command
}

/// Both compile for iOS. No flag keeps them from saying that a module is for another target than the one that they are given.
#[test]
fn both_compilers_take_the_targets_of_ios() {
    let ios = |target: &&Target| target.name.starts_with("aarch64-ios");
    for target in ALL.into_iter().filter(ios) {
        let modules = modules_for("ios", target);
        for (name, clang) in [("apple", apple_clang as Clang), ("llvm", llvm_clang)] {
            let output = folder(&format!("target-ios-objects-{}-{name}", target.name));
            let flag = format!("--target={}", target.triple);
            let command = || {
                let mut command = plain(clang);
                command.arg(&flag).arg("-ffp-contract=off");
                command
            };
            objects(&output, &modules, command, "-O1");
        }
    }
}

/// The first bytes of an object: those of ELF or of nothing, and the number of the processor where that has it.
fn start_of_object(target: &Target) -> (&'static [u8], usize, u16) {
    const ELF: &[u8] = b"\x7fELF";
    match target.c_rules {
        CRules::StandardArm64 => (ELF, 18, 0xb7),
        CRules::SystemVX64 => (ELF, 18, 0x3e),
        CRules::WindowsArm64 => (b"", 0, 0xaa64),
        CRules::WindowsX64 => (b"", 0, 0x8664),
        CRules::AppleArm64 => unreachable!("Apple's objects are tested by linking them"),
    }
}

#[test]
fn llvm_makes_objects_for_every_other_target() {
    let others: Vec<&Target> = ALL.into_iter().filter(|it| !is_apple(it)).collect();
    assert_eq!(others.len(), 5);
    for target in others {
        let modules = modules_for("objects", target);
        let output = folder(&format!("target-objects-{}", target.name));
        // Clang adds a version to some of these names, and would say that the module has none.
        let command = || {
            let mut command = plain(llvm_clang);
            command.arg(format!("--target={}", target.triple));
            command.args(["-ffp-contract=off", "-Wno-override-module"]);
            command
        };
        let (magic, at, processor) = start_of_object(target);
        for level in ["-O1", "-O3"] {
            for object in objects(&output.join(level), &modules, command, level) {
                let bytes = fs::read(&object).unwrap();
                assert!(bytes.starts_with(magic), "{}", object.display());
                let found = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
                assert_eq!(found, processor, "{}", object.display());
            }
        }
    }
}

/// How C passes values is known for Apple's ARM64 only. By the rules of another platform, a call would give wrong values.
#[test]
fn c_is_refused_for_each_target_with_other_rules() {
    // All of the border is refused, so these take and give nothing.
    let mut calls = Crate::new("app");
    let callee = calls.import("callee", &[], ty::unit());
    let mut main = Builder::new(&[], ty::u8());
    main.call(ty::unit(), function(callee, &[]), &[]);
    calls.function("main", main.done());
    let mut is_called = Crate::new("app");
    let exported = Builder::new(&[], ty::unit()).give(unit());
    let path = is_called.path("exported");
    let crossing = Crossing::entry(&path, &exported, Some("exported"));
    is_called.record(&path, &crossing.record());
    is_called.function("exported", exported);
    is_called.function("main", Builder::new(&[], ty::u8()).done());

    for (own, place) in [(&calls, "app::main"), (&is_called, "app::exported")] {
        for target in ALL {
            let name = format!("target-c-{}", target.name);
            let options = ["--target", target.name];
            let (output, _) = translate_with(&name, &options, "app", &[own.file()]);
            let said = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.success(), is_apple(target), "{said}");
            let name = target.name;
            let why = format!(
                "in `{place}`: calling C or being called by it isn't supported for `{name}` yet"
            );
            assert!(is_apple(target) || said.contains(&why), "{said}");
        }
    }
}

/// The random programs of the judge call each other by pointers of C's. Nothing of C is in those, so no rule of C counts.
#[test]
fn each_target_has_pointers_of_c_to_the_program_s_own_functions() {
    let mut own = Crate::new("app");
    let mut callee = Builder::new(&[ty::u8(), ty::u128()], ty::u8());
    let first = callee.set(ty::u8(), rvalue::operand(copy(0)));
    let callee = own.function("callee", callee.give(first));
    let mut main = Builder::new(&[], ty::u8());
    let pointer = main.set(ty::non_null(), rvalue::c_function_pointer(callee));
    let operands = [constant(ty::u8(), 3), constant(ty::u128(), 4)];
    let given = main.call(ty::u8(), indirect_c(pointer), &operands);
    own.function("main", main.give(given));
    for target in ALL {
        let name = format!("target-pointer-{}", target.name);
        let options = ["--target", target.name];
        let (output, folder) = translate_with(&name, &options, "app", &[own.file()]);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && said.is_empty(), "{said}");
        let text = text_of(&files_in(&folder));
        assert!(text.contains("app::callee::entry\"("), "{text}");
    }
}

#[test]
fn only_a_known_target_is_taken() {
    for words in [&["--target", "aarch64-tvos"][..], &["--target"]] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_translate"));
        let output = command.arg("ir").args(words).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{words:?}");
    }
    let mut names: Vec<&str> = ALL.iter().map(|target| target.name).collect();
    for name in &names {
        assert_eq!(Target::named(name).map(|target| target.name), Some(*name));
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), ALL.len());
}
