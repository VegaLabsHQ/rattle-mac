//! How a program is split into modules, and which of them an edit changes.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use support::bodies::Crate;
use support::build::Builder;
use support::encode::{constant, function, ty};
use support::two::{Numbers, PLAIN, expected, library, program};
use support::wide::crate_of_all;
use support::{folder, link, modules, split, write_files};
use translate::modules::Module;
use translate::sha256::{hex, hex_of, sha256};

type Modules = BTreeMap<String, Module>;

/// The program of two crates, with these numbers in it.
fn two(name: &str, numbers: &Numbers) -> Modules {
    let files = [program().file(), library(numbers).file()];
    split(&format!("modules-{name}"), "program", &files, 4).unwrap()
}

/// The names of the modules that differ.
fn changed<'a>(before: &'a Modules, after: &Modules) -> BTreeSet<&'a str> {
    assert!(before.keys().eq(after.keys()), "there are other modules");
    let differs = |(name, module): &(&'a String, &Module)| after[*name].key != module.key;
    let names = before.iter().filter(differs);
    names.map(|(name, _)| name.as_str()).collect()
}

/// The lines that define something in a module, but for what a module's private data is.
fn definitions(module: &Module) -> impl Iterator<Item = &str> {
    let is_data = |line: &str| line.starts_with('@') && !line.contains(" = external ");
    module
        .text
        .lines()
        .filter(move |line| line.starts_with("define ") || is_data(line))
}

/// The modules that define an item with this path.
fn with<'a>(all: &'a Modules, path: &str) -> BTreeSet<&'a str> {
    let end = format!(".{path}\"");
    let defines = |module: &Module| definitions(module).any(|line| line.contains(&end));
    let own = all.iter().filter(|(_, module)| defines(module));
    own.map(|(name, _)| name.as_str()).collect()
}

/// The examples that NIST gives with FIPS 180-4.
#[test]
fn sha256_of_the_examples() {
    let examples = [
        (
            "abc".to_string(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".to_string(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (
            "a".repeat(1_000_000),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ),
    ];
    for (text, expected) in examples {
        assert_eq!(hex(text.as_bytes()), expected);
        assert_eq!(sha256(text.as_bytes())[0], expected_byte(expected));
    }
}

fn expected_byte(hex: &str) -> u8 {
    u8::from_str_radix(&hex[..2], 16).unwrap()
}

/// What another program says the SHA-256 of these files is.
fn shasum(files: &[std::path::PathBuf]) -> Vec<String> {
    let output = Command::new("shasum")
        .args(["-a", "256"])
        .args(files)
        .output();
    let text = String::from_utf8(output.unwrap().stdout).unwrap();
    let first = |line: &str| line.split(' ').next().unwrap().to_string();
    text.lines().map(first).collect()
}

/// The last block has room for the length only up to 55 bytes, and there is a last one even after 64.
#[test]
fn sha256_of_what_is_read_in_parts() {
    /// Gives a few bytes at a time.
    struct Slow<'a>(&'a [u8]);
    impl std::io::Read for Slow<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = buffer.len().min(self.0.len()).min(65_537);
            let (own, rest) = self.0.split_at(count);
            buffer[..count].copy_from_slice(own);
            self.0 = rest;
            Ok(count)
        }
    }
    let bytes: Vec<u8> = (0..(5 << 19) + 77u32)
        .map(|number| (number * 7 + number / 251) as u8)
        .collect();
    let part = 1 << 20;
    for length in [
        0,
        1,
        55,
        64,
        part - 1,
        part,
        part + 1,
        2 * part,
        2 * part + 63,
        bytes.len(),
    ] {
        assert_eq!(
            hex_of(Slow(&bytes[..length])).unwrap(),
            hex(&bytes[..length]),
            "{length}"
        );
    }
}

#[test]
fn sha256_at_each_length() {
    let texts: Vec<Vec<u8>> = (0..200u8)
        .map(|count| (0..count).map(|n| n.wrapping_mul(37) ^ count).collect())
        .collect();
    let files = write_files(&folder("modules-lengths"), &texts);
    let own: Vec<String> = texts.iter().map(|text| hex(text)).collect();
    assert_eq!(own, shasum(&files));
}

#[test]
fn a_key_is_the_hash_of_the_file() {
    let files = [program().file(), library(&Numbers::default()).file()];
    let written = modules("modules-written", "program", &files);
    let all = two("keys", &Numbers::default());
    let names: Vec<String> = all.keys().map(|name| format!("{name}.ll")).collect();
    let written_names: Vec<&str> = written
        .iter()
        .map(|path| path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(written_names, names);
    let keys: Vec<&str> = all.values().map(|module| module.key.as_str()).collect();
    assert_eq!(shasum(&written), keys);
}

#[test]
fn an_edit_changes_only_the_modules_that_have_it() {
    type Edit = fn(&mut Numbers);
    let before = two("before", &Numbers::default());
    let edits: [(&str, bool, Edit); 6] = [
        ("library::plain", false, |it| it.plain += 1),
        ("library::NUMBER", false, |it| it.initial += 1),
        ("library::inline", true, |it| it.inline += 1),
        ("library::inner", true, |it| it.inner += 1),
        ("library::generic", true, |it| it.generic += 1),
        ("library::circle_method", true, |it| it.method += 1),
    ];
    for (path, is_in_several, edit) in edits {
        let mut numbers = Numbers::default();
        edit(&mut numbers);
        let after = two("after", &numbers);
        let changed = changed(&before, &after);
        let mut own = with(&before, path);
        if path == "library::circle_method" {
            // The edit is of all three methods.
            own.extend(with(&before, "library::square_method"));
            own.extend(with(&before, "library::triangle_method"));
        }
        assert_eq!(changed, own, "{path}");
        assert_eq!(changed.len() > 1, is_in_several, "{path}: {changed:?}");
        assert!(changed.len() < before.len(), "{path} is everywhere");
    }
}

#[test]
fn a_new_function_leaves_the_others_where_they_are() {
    let before = two("new-before", &Numbers::default());
    let mut own = library(&Numbers::default());
    let extra = Builder::new(&[], ty::u8());
    let extra = own.function("extra", extra.done());
    // Its caller takes the place of a function that nothing else has changed.
    let mut caller = Builder::new(&[], ty::u8());
    caller.call(ty::u8(), function(extra, &[]), &[]);
    let caller = own.function("caller", caller.done());
    let files = [program().file(), own.file()];
    // Nothing calls it, so it isn't in the program.
    let after = split("modules-new-unused", "program", &files, 4).unwrap();
    assert_eq!(changed(&before, &after), BTreeSet::new());

    let start = |own: &mut Crate, calls: &[u64]| {
        let mut main = Builder::new(&[], ty::u8());
        for id in calls {
            main.call(ty::u8(), function(*id, &[]), &[]);
        }
        let program = support::encode::id("program::main");
        main.call(ty::u8(), function(program, &[]), &[]);
        own.function("main", main.give(constant(ty::u8(), 0)));
    };
    let translate = |name: &str, calls: &[u64]| {
        let mut first = Crate::new("first");
        start(&mut first, calls);
        let files = [first.file(), program().file(), own.file()];
        split(name, "first", &files, 4).unwrap()
    };
    let (before, after) = (
        translate("modules-new-none", &[]),
        translate("modules-new-one", &[caller]),
    );
    let mut expected = with(&after, "library::extra");
    expected.extend(with(&after, "library::caller"));
    expected.extend(with(&after, "first::main"));
    assert_eq!(changed(&before, &after), expected);
    assert!(expected.len() < 5, "{expected:?}");
}

#[test]
fn a_module_has_about_64_functions() {
    let (wide, functions) = crate_of_all();
    let all = split("modules-wide", "wide", &[wide.file()], 4).unwrap();
    assert!(all.len().is_power_of_two(), "{} modules", all.len());
    // `main`, and what the runtime calls and what stands for a method that is missing.
    let count = |module: &Module| {
        let is_function = |line: &&str| line.starts_with("define ");
        definitions(module).filter(is_function).count()
    };
    assert_eq!(all.values().map(count).sum::<usize>(), functions + 3);
    let average = functions as f64 / all.len() as f64;
    assert!((48.0..=96.0).contains(&average), "{average} on average");
    for (name, module) in &all {
        let own = count(module) as f64;
        // A hash that spreads them well leaves none with far more or fewer.
        assert!(own > average / 2.0 && own < average * 2.0, "{name}: {own}");
    }
}

/// The path in the symbol that a line defines.
fn path_of(line: &str) -> &str {
    let start = line.find("@\"").unwrap();
    line[start + 19..].split('"').next().unwrap()
}

#[test]
fn items_are_in_modules_of_their_own_crate() {
    let all = two("homes", &Numbers::default());
    let mut seen = BTreeSet::new();
    for (name, module) in &all {
        let home = name.split('.').next().unwrap();
        for line in definitions(module) {
            if line.contains("linkonce_odr") || line.contains(" private ") || !line.contains("@\"")
            {
                continue;
            }
            let path = path_of(line);
            assert!(
                path.starts_with(&format!("{home}::")),
                "{path} is in {name}"
            );
            seen.insert(path);
            let what = format!(" {}", &line[line.find("@\"").unwrap()..]);
            let symbol = what.split_inclusive('"').take(2).collect::<String>();
            let others = all.values().flat_map(definitions);
            let with_symbol = others.filter(|other| {
                let own = other.split_inclusive('"').take(2).collect::<String>();
                own.ends_with(symbol.trim_start())
            });
            assert_eq!(with_symbol.count(), 1, "{path} is defined more than once");
        }
    }
    for path in [
        "library::plain",
        "library::generic",
        "library::NUMBER",
        "library::LOCAL",
        "library::circle",
        "program::main",
        "program::user0",
    ] {
        assert!(seen.contains(path), "nothing has `{path}`");
    }
    assert!(seen.len() as u64 > 2 * PLAIN);
    for home in ["library", "program"] {
        let own = all.keys().filter(|name| name.starts_with(home));
        assert_eq!(own.count(), 4, "{home}");
    }
}

#[test]
fn what_is_inline_is_copied_where_it_is_used() {
    let all = two("copies", &Numbers::default());
    for path in ["library::inline", "library::inner", "library::open"] {
        let end = format!(".{path}\"");
        let own = with(&all, path);
        assert!(own.len() < all.len(), "{path} is everywhere");
        for (name, module) in &all {
            let lines = || module.text.lines().filter(|line| line.contains(&end));
            assert_eq!(lines().count() > 0, own.contains(name.as_str()), "{path}");
            let definition = |line: &&str| line.starts_with("define linkonce_odr hidden ");
            let is_other =
                |line: &&str| line.starts_with("define ") || line.starts_with("declare ");
            assert_eq!(
                lines().filter(definition).count(),
                lines().filter(is_other).count()
            );
        }
    }
    // Modules of both crates have a copy, and so do those that only use what uses it.
    let own = with(&all, "library::inner");
    assert_eq!(own, with(&all, "library::inline"));
    assert!(
        own.iter().any(|name| name.starts_with("program.")),
        "{own:?}"
    );
    assert!(
        own.iter().any(|name| name.starts_with("library.")),
        "{own:?}"
    );
    // A table points to a size and alignment, which its module has for itself.
    let layouts = with(&all, "layout.4.4");
    let mut tables = with(&all, "library::circle");
    tables.extend(with(&all, "library::square"));
    tables.extend(with(&all, "library::triangle"));
    assert_eq!(layouts, tables);
}

#[test]
fn what_is_in_a_module_is_in_order() {
    for (name, module) in two("order", &Numbers::default()) {
        let symbol = |line: &str| {
            let own = &line[line.find('@').unwrap()..];
            let end = match own.strip_prefix("@\"") {
                Some(quoted) => quoted.find('"').unwrap() + 2,
                None => own.find(['(', ' ']).unwrap(),
            };
            own[..end].to_string()
        };
        let defined: Vec<String> = definitions(&module).map(symbol).collect();
        let is_declared =
            |line: &&str| line.starts_with("declare ") || line.contains(" = external ");
        let declared: Vec<String> = module
            .text
            .lines()
            .filter(is_declared)
            .map(symbol)
            .collect();
        for list in [&defined, &declared] {
            assert!(list.windows(2).all(|pair| pair[0] < pair[1]), "{name}");
        }
        assert!(
            !defined.iter().any(|symbol| declared.contains(symbol)),
            "{name}"
        );
    }
}

/// The copies of an inline function are one to the linker, so that it has one address.
#[test]
fn a_program_of_many_modules_runs() {
    let numbers = Numbers::default();
    let files = [program().file(), library(&numbers).file()];
    let mut modules = modules("modules-running", "program", &files);
    assert!(modules.len() > 7);
    let folder = folder("modules-running-executable");
    // The harness wants the program of another test too.
    let unprobed = folder.join("unprobed.c");
    std::fs::write(
        &unprobed,
        "unsigned char unprobed_main(void) { return 0; }\n",
    )
    .unwrap();
    modules.push(unprobed);
    for level in ["-O1", "-O3"] {
        let executable = folder.join(format!("two{level}"));
        link("harness.c", &modules, level, &executable);
        let output = Command::new(&executable).arg("0").output().unwrap();
        let line = String::from_utf8(output.stdout).unwrap();
        assert_eq!(line, format!("{} exit 0\n", expected(&numbers)), "{level}");
    }
}
