//! The modules depend on the program alone: not on the order in which anything was found, nor on how many
//! threads there were, nor on the folder.

mod support;

use std::collections::{BTreeMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use std::{fs, slice, thread};
use support::bodies::{Crate, Crossing, Impl};
use support::build::Builder;
use support::cases::all_cases;
use support::encode::{
    Code, constant, copy, from_table, function, id, initial, intrinsic, known, method, rvalue,
    statement, table_part, term, ty,
};
use support::two::{Numbers, library, program};
use support::wide::crate_of_all;
use support::{files_in, folder, split, translate, write_files};
use translate::{Sources, Variadics};

/// The text of each module.
type Texts = BTreeMap<String, String>;

fn texts(name: &str, crate_name: &str, crates: &[Crate], threads: usize) -> Texts {
    let files: Vec<Vec<u8>> = crates.iter().map(Crate::file).collect();
    let modules = split(&format!("stable-{name}"), crate_name, &files, threads).unwrap();
    let text = |(name, module): (String, translate::modules::Module)| (name, module.text);
    modules.into_iter().map(text).collect()
}

/// Functions that call the runtime's functions with more arguments or fewer.
fn crate_of_calls() -> Crate {
    let mut own = Crate::new("calls");
    let mut main = Builder::new(&[], ty::u8());
    for number in 0..40 {
        let mut it = Builder::new(&[], ty::u8());
        for name in ["close", "read", "write"] {
            let operands = vec![constant(ty::u64(), 0); 1 + number % 5];
            let call = rvalue::intrinsic(intrinsic::system_call(name), &operands);
            it.set(ty::i64(), call);
        }
        let it = own.function(&format!("function{number}"), it.done());
        main.call(ty::u8(), function(it, &[]), &[]);
    }
    own.function("main", main.done());
    own
}

/// Functions that C calls, each of which uses thread locals of its own.
fn crate_of_entries() -> Crate {
    let mut own = Crate::new("entries");
    for number in 0..40 {
        let mut it = Builder::new(&[], ty::u8());
        for part in 0..3 {
            let local = own.thread_local(&format!("LOCAL{number}_{part}"), &[], ty::u64());
            it.set(ty::raw(), rvalue::thread_local_pointer(local));
        }
        let (name, it) = (format!("entry{number}"), it.done());
        let path = own.path(&name);
        own.record(&path, &Crossing::entry(&path, &it, Some(&name)).record());
        own.function(&name, it);
    }
    own.function("main", Builder::new(&[], ty::u8()).done());
    own
}

/// Programs that together have every kind of item, and the crate that each starts in.
fn programs() -> [(&'static str, Vec<Crate>); 5] {
    [
        ("entries", vec![crate_of_entries()]),
        ("calls", vec![crate_of_calls()]),
        ("cases", vec![all_cases().own]),
        ("wide", vec![crate_of_all().0]),
        ("program", vec![program(), library(&Numbers::default())]),
    ]
}

#[test]
fn the_order_of_the_input_changes_nothing() {
    for (start, crates) in programs() {
        let expected = texts("in-order", start, &crates, 1);
        let mut reversed: Vec<Crate> = crates.iter().map(Crate::reversed).collect();
        assert!(
            expected == texts("reversed", start, &reversed, 1),
            "{start}"
        );
        reversed.reverse();
        assert!(expected == texts("files", start, &reversed, 3), "{start}");
    }
}

#[test]
fn the_number_of_threads_changes_nothing() {
    for (start, crates) in programs() {
        let expected = texts("one-thread", start, &crates, 1);
        for threads in [2, 3, 15, 64] {
            // Which thread finds what is by chance.
            for _ in 0..5 {
                let own = texts("threads", start, &crates, threads);
                assert!(expected == own, "{start} on {threads} threads");
            }
        }
    }
}

#[test]
fn the_folder_changes_nothing() {
    let crates = [program().file(), library(&Numbers::default()).file()];
    let run = |name: &str, threads: &str| {
        let folder = folder(name);
        let output = folder.join("some").join("where");
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_translate"));
        command.args(["ir", "--threads", threads, "program"]);
        command.arg(&output).args(write_files(&folder, &crates));
        assert!(command.output().unwrap().status.success());
        let read = |path: &std::path::PathBuf| {
            let name = path.file_name().unwrap().to_owned();
            (name, fs::read(path).unwrap())
        };
        files_in(&output).iter().map(read).collect::<Vec<_>>()
    };
    let first = run("stable-folder", "1");
    assert!(first.len() > 7);
    assert!(first == run("stable-another-folder-with-a-longer-name", "15"));
}

const TRAITS: u32 = 12;

fn trait_of(number: u32) -> u64 {
    id(&format!("app::Trait{number}"))
}

/// Adds a table of the impl of each trait to a function, and gives their addresses.
fn tables_of(it: &mut Builder, numbers: impl Iterator<Item = u32>) -> Vec<Code> {
    let table = |number: u32| {
        let witness = it.term(term::witness(id(&format!("app::impl{number}")), &[]));
        it.set(ty::non_null(), rvalue::table_pointer(witness))
    };
    numbers.map(table).collect()
}

/// Translates a program on several numbers of threads, and expects its last item to be found.
fn finds(name: &str, own: &Crate, last: &str) {
    let expected = texts(name, "app", slice::from_ref(own), 1);
    let text: String = expected.values().map(String::as_str).collect();
    assert!(text.contains(last), "`{last}` wasn't found");
    for threads in [2, 15] {
        assert!(expected == texts(name, "app", slice::from_ref(own), threads));
    }
}

/// What opens each trait finds the impl of the next. So the tables are only all known after as many rounds.
#[test]
fn tables_that_are_found_one_after_another() {
    let mut own = Crate::new("app");
    for number in 0..TRAITS {
        let mut open = Builder::new(&[ty::non_null()], ty::u64());
        let result = open.variable(ty::u64());
        let next = open.variable(ty::non_null());
        let value = constant(ty::u64(), u64::from(number));
        let mut inner = vec![statement::assign(result, rvalue::operand(value))];
        let mut terms = Vec::new();
        if number + 1 < TRAITS {
            // The witness that was opened is the term 0.
            let witness = id(&format!("app::impl{}", number + 1));
            terms.push(term::witness(witness, &[]));
            inner.push(statement::assign(next, rvalue::table_pointer(1)));
            let open_next = function(id(&format!("app::open{}", number + 1)), &[]);
            inner.push(statement::call(result, open_next, &[copy(next)]));
        }
        let trait_id = trait_of(number);
        open.add(statement::with_witness(
            copy(0),
            trait_id,
            &terms,
            &[],
            &inner,
        ));
        let open = open.give(copy(result));
        own.function(&format!("open{number}"), open);
        let it = Impl {
            trait_id,
            ..Impl::default()
        };
        own.implement(&format!("impl{number}"), it);
    }
    let mut main = Builder::new(&[], ty::u8());
    let first = tables_of(&mut main, 0..1);
    main.call(ty::u64(), function(id("app::open0"), &[]), &first);
    own.function("main", main.done());
    finds("rounds", &own, "app::impl11\" = hidden constant");
    finds("rounds", &own, "app::open11\"(ptr");
}

/// Only the method in one table calls that of the next. So the methods that tables need are only all known after
/// as many rounds, also if the tables are.
#[test]
fn methods_that_are_found_one_after_another() {
    for are_tables_known in [false, true] {
        let mut own = Crate::new("app");
        for number in 0..TRAITS {
            let mut it = Builder::new(&[ty::non_null()], ty::u64());
            let mut result = constant(ty::u64(), u64::from(number));
            if number + 1 < TRAITS {
                // This one would give the table's own address, but nothing runs.
                let table = if are_tables_known {
                    copy(0)
                } else {
                    tables_of(&mut it, number + 1..number + 2).remove(0)
                };
                let next = method(from_table(table.clone()), trait_of(number + 1), 0, &[]);
                result = it.call(ty::u64(), next, &[table]);
            }
            let it = own.function(&format!("method{number}"), it.give(result));
            let it = Impl {
                trait_id: trait_of(number),
                methods: vec![(it, vec![])],
                ..Impl::default()
            };
            own.implement(&format!("impl{number}"), it);
        }
        let mut main = Builder::new(&[], ty::u8());
        let count = if are_tables_known { TRAITS } else { 1 };
        let table = tables_of(&mut main, 0..count).remove(0);
        let first = method(from_table(table.clone()), trait_of(0), 0, &[]);
        main.call(ty::u64(), first, &[table]);
        own.function("main", main.done());
        finds("methods", &own, "app::method11\"(ptr");
        finds(
            "methods",
            &own,
            "app::impl11\" = hidden constant { [0 x ptr], i64, [1 x ptr] } { [0 x ptr] [], i64 0, [1 x ptr] [ptr @",
        );
    }
}

/// The numbers of a trait's tables are in the order of the tables' symbols, and not that in which they were found.
/// These are more tables than a thread writes at once, and all have a part of one layout.
#[test]
fn many_tables_of_one_trait() {
    const IMPLS: usize = 200;
    let mut own = Crate::new("app");
    let mut main = Builder::new(&[], ty::u8());
    for number in 0..IMPLS {
        // Only the method finds the table of another trait's impl.
        let other = Impl {
            trait_id: trait_of(1),
            ..Impl::default()
        };
        own.implement(&format!("other{number}"), other);
        let mut it = Builder::new(&[], ty::u64());
        let witness = it.term(term::witness(id(&format!("app::other{number}")), &[]));
        it.set(ty::non_null(), rvalue::table_pointer(witness));
        let it = it.give(constant(ty::u64(), number as u64));
        let it = own.function(&format!("method{number}"), it);
        let it = Impl {
            trait_id: trait_of(0),
            terms: vec![term::of(ty::u32())],
            parts: vec![0],
            methods: vec![(it, vec![])],
            ..Impl::default()
        };
        own.implement(&format!("impl{number}"), it);
    }
    let mut open = Builder::new(&[ty::non_null()], ty::u64());
    open.set(ty::u64(), rvalue::size_from(table_part(copy(0), 0)));
    open.call(
        ty::u64(),
        method(from_table(copy(0)), trait_of(0), 0, &[]),
        &[],
    );
    let result = open.variable(ty::u64());
    let one = statement::assign(result, rvalue::operand(constant(ty::u64(), 1)));
    let opened = statement::with_witness(copy(0), trait_of(0), &[], &[], &[one]);
    open.add(opened);
    let open = own.function("open", open.give(copy(result)));
    for table in tables_of(&mut main, 0..IMPLS as u32) {
        main.call(ty::u64(), function(open, &[]), &[table]);
    }
    own.function("main", main.done());
    let all = texts("many-tables", "app", slice::from_ref(&own), 1);
    assert!(all == texts("many-tables", "app", slice::from_ref(&own), 15));
    let text: String = all.into_values().collect();
    for number in 0..IMPLS {
        let count = |what: String| text.matches(&what).count();
        // Nothing looks for this one among those of its trait, so it has no number.
        let other = "{ [0 x ptr], i64, [1 x ptr] } { [0 x ptr] [], i64 0, [1 x ptr] [ptr null] }";
        let other = format!("app::other{number}\" = hidden constant {other}");
        assert_eq!(count(other), 1, "{number}");
        let is_method = |line: &&str| {
            line.starts_with("define ") && line.contains(&format!("app::method{number}\""))
        };
        assert_eq!(text.lines().filter(is_method).count(), 1, "{number}");
    }

    // A table has its number, the address of its part's size and alignment, and that of its method.
    let table = |line: &str| {
        let (symbol, rest) =
            line.split_once(" = hidden constant { [0 x ptr], i64, [2 x ptr] } ")?;
        let (number, _) = rest
            .strip_prefix("{ [0 x ptr] [], i64 ")?
            .split_once(", [2 x ptr] [ptr @\"")?;
        Some((symbol.to_string(), number.parse::<usize>().unwrap()))
    };
    let mut tables: Vec<(String, usize)> = text.lines().filter_map(table).collect();
    tables.sort();
    let numbers: Vec<usize> = tables.into_iter().map(|(_, number)| number).collect();
    assert_eq!(numbers, (0..IMPLS).collect::<Vec<_>>());

    let is_start = |line: &&str| line.starts_with("define ") && line.contains("app::open\"");
    let body = text.lines().skip_while(|line| !is_start(line));
    let mut body = body.take_while(|line| *line != "}");
    let switch = body.find(|line| line.starts_with("  switch i64 ")).unwrap();
    assert_eq!(switch.matches(" i64 ").count(), IMPLS + 1);
    assert!((0..IMPLS).all(|number| switch.contains(&format!(" i64 {number}, label "))));
}

/// If two of these arguments had one hash, the program would be refused.
#[test]
fn each_generic_argument_has_a_hash_of_its_own() {
    let mut own = Crate::new("app");
    let named = ["One", "Two"].map(|name| own.structure(name, 0, &[], &[ty::u8()]));
    let wrapper = own.structure("Wrapper", 1, &[], &[ty::u8()]);
    let pair = own.structure("Pair", 2, &[], &[ty::u8()]);
    let mut witness = |name: &str, generics: u32| {
        let it = Impl {
            trait_id: trait_of(0),
            generics,
            ..Impl::default()
        };
        own.implement(name, it)
    };
    let witnesses =
        [("impl0", 0), ("impl1", 0), ("impl2", 1)].map(|(name, count)| witness(name, count));

    let mut main = Builder::new(&[], ty::u8());
    let scalars = [
        ty::unit(),
        ty::boolean(),
        ty::raw(),
        ty::non_null(),
        ty::u8(),
        ty::u16(),
        ty::u32(),
        ty::u64(),
        ty::u128(),
        ty::i8(),
        ty::i16(),
        ty::i32(),
        ty::i64(),
        ty::i128(),
        ty::f32(),
        ty::f64(),
        ty::maybe_f32(),
        ty::maybe_f64(),
    ];
    let mut arguments: Vec<u32> = scalars
        .iter()
        .map(|it| main.term(term::of(it.clone())))
        .collect();
    let (byte, word) = (arguments[4], arguments[6]);
    let more = [
        term::array(ty::u8(), 0),
        term::array(ty::u8(), 4),
        term::array(ty::u32(), 4),
        term::simd(ty::u8(), 4),
        term::simd(ty::u8(), 8),
        term::uninit(ty::u8()),
        term::uninit(ty::u32()),
        term::named(named[0], &[]),
        term::named(named[1], &[]),
        term::named(wrapper, &[byte]),
        term::named(wrapper, &[word]),
        term::named(pair, &[byte, word]),
        term::named(pair, &[word, byte]),
        term::number(0),
        term::number(4),
        term::witness(witnesses[0], &[]),
        term::witness(witnesses[1], &[]),
        term::witness(witnesses[2], &[]),
        term::witness(witnesses[2], &[byte]),
        term::witness(witnesses[2], &[word]),
    ];
    arguments.extend(more.map(|it| main.term(it)));
    let mut it = Builder::new(&[], ty::u8());
    it.function.generics = 1;
    let generic = own.function("generic", it.done());
    for argument in &arguments {
        main.call(ty::u8(), function(generic, &[known(*argument)]), &[]);
    }
    own.function("main", main.done());
    let text: String = texts("arguments", "app", &[own], 1).into_values().collect();
    let is_copy = |line: &&str| line.starts_with("define ") && line.contains("app::generic\"");
    assert_eq!(text.lines().filter(is_copy).count(), arguments.len());
}

/// Each thread waits with its first module until another has one too. If only one thread works, that never ends.
#[test]
fn as_many_threads_work_as_are_asked_for() {
    let folder = folder("stable-workers");
    let paths = write_files(&folder, &[crate_of_all().0.file()]);
    let workers = |count: usize| {
        let (seen, changed) = (Mutex::new(HashSet::new()), Condvar::new());
        let threads = NonZeroUsize::new(count).unwrap();
        let sources = Sources {
            target: &translate::target::AARCH64_MACOS,
            crate_name: "wide",
            is_library: false,
            paths: &paths,
            variadics: &Variadics::new(),
            has_debug_info: true,
            sanitizer: None,
            keeps_frames: false,
        };
        let result = translate::translate(sources, threads, |_| {
            let mut seen = seen.lock().unwrap();
            seen.insert(thread::current().id());
            changed.notify_all();
            let limit = Duration::from_secs(60);
            let all = changed.wait_timeout_while(seen, limit, |seen| seen.len() < count);
            assert!(
                !all.unwrap().1.timed_out(),
                "fewer than {count} threads work"
            );
            Ok(())
        });
        result.unwrap();
        seen.into_inner().unwrap().len()
    };
    for count in [1, 2, 5] {
        assert_eq!(workers(count), count);
    }
}

// ---- The hash in a symbol, as `names.rs` describes it. With this the test finds two items that share one.

const FACTORS: [u64; 2] = [0xff51_afd7_ed55_8ccd, 0xc4ce_b9fe_1a85_ec53];

fn mix(hash: u64, word: u64) -> u64 {
    let mut hash = hash ^ word;
    for factor in FACTORS {
        hash = (hash ^ hash >> 33).wrapping_mul(factor);
    }
    hash ^ hash >> 33
}

/// The word that gives this if it is mixed with 0.
fn unmix(mut hash: u64) -> u64 {
    hash ^= hash >> 33;
    for factor in FACTORS.into_iter().rev() {
        // Newton's method doubles how many of the low bits are right, and an odd number starts with 3.
        let inverse = (0..5).fold(factor, |so_far, _| {
            so_far.wrapping_mul(2u64.wrapping_sub(factor.wrapping_mul(so_far)))
        });
        assert_eq!(inverse.wrapping_mul(factor), 1);
        hash = hash.wrapping_mul(inverse);
        hash ^= hash >> 33;
    }
    hash
}

/// The hash of each kind before anything else is added.
fn start(kind: u64) -> u64 {
    mix(0, kind + 1)
}

const FUNCTION: u64 = 0;
const STATIC: u64 = 2;
const CONST: u64 = 10;

/// The hash of a function with one generic argument, but for that.
fn before_argument(path: &str) -> u64 {
    mix(mix(start(FUNCTION), id(path)), 1)
}

/// The number that gives a function this hash, as its only generic argument.
fn number_for(path: &str, hash: u64) -> u64 {
    let argument = unmix(hash) ^ before_argument(path);
    unmix(argument) ^ start(CONST)
}

/// A program that uses `app::first` for the number 7, `app::second` for this one, and a static.
fn with_number(number: u64) -> Crate {
    let mut own = Crate::new("app");
    for name in ["first", "second"] {
        let mut it = Builder::new(&[], ty::u64());
        it.function.generics = 1;
        let value = it.set(ty::u64(), rvalue::const_value(0));
        own.function(name, it.give(value));
    }
    let zero = initial::scalar(ty::u64(), 0);
    own.statics("STATIC", &[], ty::u64(), zero, false);
    let mut main = Builder::new(&[], ty::u8());
    for (name, number) in [("first", 7), ("second", number)] {
        let number = main.term(term::number(number));
        let named = function(id(&format!("app::{name}")), &[known(number)]);
        main.call(ty::u64(), named, &[]);
    }
    main.set(ty::raw(), rvalue::static_pointer(id("app::STATIC")));
    own.function("main", main.done());
    own
}

#[test]
fn two_items_with_one_hash_are_an_error() {
    let of_first = mix(before_argument("app::first"), mix(start(CONST), 7));
    let of_static = mix(start(STATIC), id("app::STATIC"));
    for (what, hash) in [("app::first<7>", of_first), ("app::STATIC", of_static)] {
        let number = number_for("app::second", hash);
        let (one, other) = (what.to_string(), format!("app::second<{number}>"));
        let mut names = [one, other];
        names.sort();
        let [one, other] = names;
        let expected =
            format!("in `{one}`: its symbol would be that of `{other}`, with the hash {hash:016x}");
        let files = [with_number(number).file()];
        for threads in [1, 15] {
            let problems = split("stable-collision", "app", &files, threads).err();
            assert_eq!(problems, Some(vec![expected.clone()]));
        }
        let (output, folder) = translate("stable-collision-command", "app", &files);
        let said = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            (output.status.code(), said),
            (Some(1), format!("error: {expected}\n"))
        );
        assert!(files_in(&folder).is_empty());

        // The hashes that this test computes are those in the symbols, and another number is no trouble.
        let text: String = texts("no-collision", "app", &[with_number(number ^ 1)], 1)
            .into_values()
            .collect();
        let path = what.split('<').next().unwrap();
        assert!(text.contains(&format!("@\"{hash:016x}.{path}\"")), "{path}");
    }
}
