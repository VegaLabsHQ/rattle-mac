//! What the emitted IR has, and that two compilers accept it.

mod support;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Mutex;
use support::bodies::{Crate, Repr};
use support::build::{Builder, crate_with_harness};
use support::cases::all_cases;
use support::encode::{
    COPY_BYTES, COPY_NONOVERLAPPING, WRAPPING, binary, constant, function, id, initial, intrinsic,
    rvalue, statement, term, ty, unit,
};
use support::{
    Clang, all_modules, apple_clang, compile, folder, llvm_clang, modules, objects, text_of,
    write_files,
};
use translate::modules::Module;
use translate::{Sanitizer, Sources, Variadics};

#[test]
fn accepted_by_both() {
    let modules = all_modules("accepted", &[]);
    let output = folder("accepted-objects");
    for (name, clang) in [("apple", apple_clang as Clang), ("llvm", llvm_clang)] {
        for level in ["-O1", "-O3"] {
            objects(
                &output.join(format!("{name}{level}")),
                &modules,
                clang,
                level,
            );
        }
    }
    let text = text_of(&modules);
    for part in ["@llvm.lifetime.start.p0(i64 8, ptr", "nocapture readonly"] {
        assert!(text.contains(part), "nothing has `{part}`");
    }
}

/// A line without what is between quotes.
fn unquoted(line: &str) -> String {
    line.split('"').step_by(2).collect::<Vec<_>>().join("\"\"")
}

#[test]
fn forbidden_facts() {
    let text = text_of(&all_modules("facts", &[]));
    let forbidden = [
        "nsw",
        "nuw",
        "nusw",
        "inbounds",
        "fast",
        "nnan",
        "ninf",
        "nsz",
        "arcp",
        "contract",
        "afn",
        "reassoc",
        "tbaa",
        "mustprogress",
        "dereferenceable",
        "exact",
        "disjoint",
        "nneg",
        "samesign",
        "willreturn",
    ];
    let mut aliases = 0;
    for line in text.lines().map(unquoted) {
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        for word in line.split(|c| !is_word(c)) {
            assert!(!forbidden.contains(&word), "`{word}` in: {line}");
        }
        // Only the space for a result, and the copy of an argument that is passed by its address.
        for (at, _) in line.match_indices("noalias") {
            aliases += 1;
            let after = &line[at + "noalias".len()..];
            let is_copy = after.starts_with(" nocapture readonly");
            let is_result = after.starts_with(" %ret");
            let is_first = line[..at].ends_with("(ptr ") && !line.starts_with("define ");
            assert!(is_copy || is_result || is_first, "{line}");
        }
    }
    assert!(aliases > 100, "only {aliases} uses of `noalias` were seen");
}

/// What a callee writes its result to can't be what it reads an argument from, since the callee is told so.
#[test]
fn a_result_does_not_go_to_where_an_argument_is() {
    let text = text_of(&modules("aliases", "cases", &[all_cases().own.file()]));
    let mut calls = 0;
    for line in text.lines().filter(|line| line.contains("call void ")) {
        let places: Vec<&str> = line
            .split("ptr noalias ")
            .skip(1)
            .map(|part| part.trim_start_matches("nocapture readonly "))
            .map(|part| part.split([',', ')']).next().unwrap())
            .collect();
        let Some((result, arguments)) = places.split_first() else {
            continue;
        };
        calls += usize::from(!arguments.is_empty());
        assert!(!arguments.contains(result), "{line}");
    }
    assert!(calls > 1, "only {calls} calls have both");
}

/// Threads get memory that is only aligned to 16 bytes, so what wants more needs room to be moved up.
#[test]
fn aligned_thread_locals_have_room_to_move() {
    let text = text_of(&modules("locals", "cases", &[all_cases().own.file()]));
    let is_local =
        |line: &&str| line.contains(" thread_local global ") && !line.contains("external");
    let locals: Vec<&str> = text.lines().filter(is_local).collect();
    assert_eq!(locals.len(), 2);
    for line in locals {
        // 128 bytes that are aligned to 128 start at most 112 bytes later.
        assert!(
            line.ends_with(" thread_local global [240 x i8] zeroinitializer, align 16"),
            "{line}"
        );
    }
}

#[test]
fn every_function_has_the_attributes() {
    let text = text_of(&all_modules("attributes", &[]));
    let definitions: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("define "))
        .collect();
    assert!(definitions.len() > 3000);
    for line in definitions {
        for part in [
            " nounwind uwtable ",
            "\"frame-pointer\"=\"non-leaf\"",
            "\"target-cpu\"=\"apple-m1\"",
            "\"probe-stack\"=\"inline-asm\" \"stack-probe-size\"=\"16384\"",
        ] {
            assert!(line.contains(part), "`{part}` isn't in: {line}");
        }
    }
    let heads = text
        .lines()
        .filter(|line| *line == "target triple = \"arm64-apple-macosx14.4.0\"");
    assert_eq!(
        heads.count(),
        text.lines()
            .filter(|line| line.starts_with("target "))
            .count()
    );
}

/// The text of the program with all cases, translated with these two options.
fn text_with(name: &str, sanitizer: Option<Sanitizer>, keeps_frames: bool) -> String {
    let paths = write_files(&folder(name), &[all_cases().own.file()]);
    let sources = Sources {
        target: &translate::target::AARCH64_MACOS,
        crate_name: "cases",
        is_library: false,
        paths: &paths,
        variadics: &Variadics::new(),
        has_debug_info: false,
        sanitizer,
        keeps_frames,
    };
    let texts = Mutex::new(BTreeMap::new());
    let take = |module: Module| {
        texts.lock().unwrap().insert(module.name, module.text);
        Ok(())
    };
    translate::translate(sources, NonZeroUsize::MIN, take).unwrap();
    let texts = texts.into_inner().unwrap();
    texts.into_values().collect()
}

#[test]
fn what_a_program_checks_and_keeps_is_an_attribute_of_every_function() {
    let usual = text_with("options-none", None, false);
    let cases = [
        (
            "address",
            Some(Sanitizer::Address),
            false,
            "sanitize_address ",
        ),
        ("thread", Some(Sanitizer::Thread), false, "sanitize_thread "),
        ("frames", None, true, " \"disable-tail-calls\"=\"true\""),
    ];
    for (name, sanitizer, keeps_frames, attribute) in cases {
        assert!(!usual.contains(attribute));
        let text = text_with(&format!("options-{name}"), sanitizer, keeps_frames);
        let is_definition = |line: &&str| line.starts_with("define ");
        let count = text.lines().filter(is_definition).count();
        assert!(count > 100, "only {count} functions");
        assert_eq!(text.matches(attribute).count(), count, "{name}");
        assert!(
            text.lines()
                .filter(is_definition)
                .all(|line| line.contains(attribute))
        );
        assert!(
            text.replace(attribute, "") == usual,
            "{name} changes something else too"
        );
    }
}

#[test]
fn the_same_input_gives_the_same_output() {
    let texts = ["first", "second"].map(|name| {
        let modules = all_modules(name, &[]);
        modules
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect::<Vec<_>>()
    });
    assert!(texts[0] == texts[1]);
}

/// Only one of the two ways to copy bytes is told that the places differ.
#[test]
fn copies_that_may_overlap_are_told_apart() {
    for (op, expected, other) in [
        (COPY_BYTES, "@llvm.memmove.", "@llvm.memcpy."),
        (COPY_NONOVERLAPPING, "@llvm.memcpy.", "@llvm.memmove."),
    ] {
        let mut own = Crate::new("app");
        let mut main = Builder::new(&[], ty::u8());
        let nothing = main.variable(ty::unit());
        let null = constant(ty::raw(), 0);
        let operands = [null.clone(), null, constant(ty::usize(), 1)];
        main.add(statement::bulk(nothing, op, &operands));
        own.function("main", main.done());
        let text = text_of(&modules(&format!("copies-{op}"), "app", &[own.file()]));
        assert!(text.contains(expected) && !text.contains(other), "{text}");
    }
}

#[test]
fn hints_become_attributes() {
    const LIMIT: &str = "\"function-inline-threshold\"=\"1280\"";
    let hints: [([bool; 3], &[&str]); 5] = [
        ([false, false, false], &[]),
        ([true, false, false], &["inlinehint"]),
        ([true, true, false], &["inlinehint", LIMIT]),
        ([false, true, false], &["noinline"]),
        ([false, false, true], &["cold"]),
    ];
    let mut own = Crate::new("app");
    let mut main = Builder::new(&[], ty::u8());
    for (number, (hints, _)) in hints.iter().enumerate() {
        let mut it = Builder::new(&[], ty::u8());
        it.function.hints = *hints;
        let it = own.function(&format!("function{number}"), it.done());
        main.call(ty::u8(), function(it, &[]), &[]);
    }
    own.function("main", main.done());
    let text = text_of(&modules("hints", "app", &[own.file()]));
    for (number, (_, expected)) in hints.iter().enumerate() {
        let is_own = |line: &&str| {
            line.starts_with("define ") && line.contains(&format!("function{number}\""))
        };
        let line = text.lines().find(is_own).unwrap();
        for word in ["inlinehint", "alwaysinline", "noinline", "cold", LIMIT] {
            let has_word = line.split(' ').any(|it| it == word);
            assert_eq!(has_word, expected.contains(&word), "{word}: {line}");
        }
    }
}

/// A crash report says which of several calls ended the program, so LLVM may not make one of them.
#[test]
fn calls_that_never_return_are_not_merged() {
    let mut own = Crate::new("app");
    let never = own.ty("Never", 0, &[], &[], Repr::default());
    let mut functions = Vec::new();
    for (name, result) in [
        ("ends", term::named(never, &[])),
        ("returns", term::of(ty::u8())),
    ] {
        let mut it = Builder::new(&[], ty::term(0));
        it.function.terms = vec![result];
        it.add(statement::repeat(&[]));
        functions.push((own.function(name, it.function), name == "ends"));
    }
    let mut main = Builder::new(&[], ty::u8());
    for (it, never_returns) in functions.iter().rev() {
        let result = if *never_returns {
            main.ty(term::named(never, &[]))
        } else {
            ty::u8()
        };
        main.call(result, function(*it, &[]), &[]);
    }
    own.function("main", main.function);
    let text = text_of(&modules("merged", "app", &[own.file()]));
    for (what, expected) in [
        ("app::ends", true),
        ("app::returns", false),
        ("app::main", false),
        ("declare void @rattle_abort", true),
    ] {
        let is_own = |line: &&str| line.contains(what) && line.starts_with(['d']);
        let line = text.lines().find(is_own).unwrap();
        let has_word = unquoted(line).split(' ').any(|word| word == "nomerge");
        assert_eq!(has_word, expected, "{line}");
    }
    // Another module only has the declaration.
    let mut user = Crate::new("user");
    let mut main = Builder::new(&[], ty::u8());
    let result = main.ty(term::named(never, &[]));
    main.call(result, function(id("app::ends"), &[]), &[]);
    user.function("main", main.function);
    let text = text_of(&modules("merged-user", "user", &[own.file(), user.file()]));
    let is_own = |line: &&str| line.contains("app::ends") && line.starts_with("declare ");
    let line = text.lines().find(is_own).unwrap();
    assert!(line.ends_with(" nomerge"), "{line}");
}

/// Each of these functions calls the one before it twice. If all were inlined, `main` would have 4096 calls.
#[test]
fn functions_that_are_always_inlined_do_not_grow_without_a_limit() {
    let mut own = crate_with_harness("app");
    let mut callee = None;
    for depth in 0..=12 {
        let mut it = Builder::new(&[], ty::unit());
        it.function.hints = [true, true, false];
        match callee {
            None => {
                it.report(constant(ty::u64(), 7));
            }
            Some(callee) => {
                for _ in 0..2 {
                    it.call(ty::unit(), function(callee, &[]), &[]);
                }
            }
        }
        callee = Some(own.function(&format!("function{depth}"), it.give(unit())));
    }
    let mut main = Builder::new(&[], ty::u8());
    main.call(ty::unit(), function(callee.unwrap(), &[]), &[]);
    own.function("main", main.done());
    let modules = modules("inlined", "app", &[own.file()]);
    for level in ["-O1", "-O2", "-O3"] {
        let mut calls = Vec::new();
        for module in &modules {
            let optimized = module.with_extension("optimized");
            let mut command = apple_clang();
            command.args([level, "-S", "-emit-llvm", "-o"]);
            compile(command.arg(&optimized).arg(module));
            let text = std::fs::read_to_string(&optimized).unwrap();
            calls.push(text.matches("call void @report(").count());
        }
        let count: usize = calls.iter().sum();
        // The smaller ones are still inlined, so there are more calls than the one in the source.
        assert!((4..1000).contains(&count), "{level}: {calls:?} calls");
    }
}

/// LLVM adds what it knows when it compiles, but nothing that is hidden from it.
#[test]
fn hidden_values_are_not_known() {
    let mut own = crate_with_harness("app");
    let mut main = Builder::new(&[], ty::u8());
    let pair = main.ty(term::array(ty::u64(), 2));
    let number = |n: u64| constant(ty::u64(), n);
    let add = |a, b| rvalue::binary(binary::add(WRAPPING), ty::u64(), a, b);
    let hide = |ty, value| rvalue::intrinsic(intrinsic::black_box(ty), &[value]);
    // 11111 is known.
    let known = main.set(ty::u64(), add(number(5555), number(5556)));
    main.report(known);
    let hidden = main.set(ty::u64(), hide(ty::u64(), number(7777)));
    let sum = main.set(ty::u64(), add(hidden, number(14445)));
    main.report(sum);
    let both = rvalue::construct(pair.clone(), 0, &[number(8888), number(9999)]);
    let both = main.set(pair.clone(), both);
    let hidden = main.set(pair.clone(), hide(pair, both));
    let second = main.set(ty::u64(), rvalue::extract(hidden, 0, 1));
    let sum = main.set(ty::u64(), add(second, number(23334)));
    main.report(sum);
    own.function("main", main.done());
    for module in modules("hidden", "app", &[own.file()]) {
        let optimized = module.with_extension("optimized");
        let mut command = apple_clang();
        command.args(["-O3", "-S", "-emit-llvm", "-o"]);
        compile(command.arg(&optimized).arg(&module));
        let text = std::fs::read_to_string(&optimized).unwrap();
        if text.contains("call void @report(") {
            assert!(text.contains("@report(i64 11111)"), "{text}");
            // The sums would be 22222 and 33333.
            assert!(!text.contains("22222") && !text.contains("33333"), "{text}");
            assert!(text.contains("14445") && text.contains("23334"), "{text}");
            return;
        }
    }
    panic!("no module reports anything");
}

#[test]
fn symbols_are_short_and_differ() {
    let text = text_of(&modules("symbols", "cases", &[all_cases().own.file()]));
    let mut symbols: Vec<&str> = Vec::new();
    // Several modules may have a copy of what is private or inline.
    let is_copy = |line: &str| line.contains(" private ") || line.contains(" linkonce_odr ");
    let is_definition = |line: &&str| {
        let is_data = line.starts_with("@\"") && !line.contains(" = external ");
        (line.starts_with("define ") || is_data) && !is_copy(line)
    };
    for line in text.lines().filter(is_definition) {
        symbols.extend(line.split('"').nth(1).filter(|_| line.contains("@\"")));
    }
    let long: Vec<&&str> = symbols
        .iter()
        .filter(|it| it.contains("nnnnnnnnnn"))
        .collect();
    assert_eq!(long.len(), 2);
    // What is cut off is the end of the path, and the hash in front tells the two apart.
    assert_eq!(long[0][17..], long[1][17..]);
    assert_ne!(long[0][..16], long[1][..16]);
    assert!(symbols.iter().all(|it| it.len() <= 417 && it.is_ascii()));
    let count = symbols.len();
    symbols.sort_unstable();
    symbols.dedup();
    assert_eq!(symbols.len(), count);
}

#[test]
fn the_limit_on_depth_is_the_file_s() {
    let aborts = |limit: u32, depth: u32| {
        let mut own = Crate::new("app");
        own.max_type_depth = limit;
        let wrapper = own.structure("Wrapper", 1, &[], &[ty::term(0)]);
        let mut main = Builder::new(&[], ty::u8());
        let mut last = main.term(term::of(ty::u32()));
        for _ in 0..depth {
            last = main.term(term::named(wrapper, &[last]));
        }
        main.set(ty::u64(), rvalue::size_of(ty::term(last)));
        own.function("main", main.give(constant(ty::u8(), 0)));
        let text = text_of(&modules(
            &format!("depth-{limit}-{depth}"),
            "app",
            &[own.file()],
        ));
        let start = text.find("define hidden noundef i8 ").unwrap();
        text[start..]
            .split("\n}")
            .next()
            .unwrap()
            .contains("@rattle_abort(i32 3)")
    };
    // The last is past where generic arguments stop otherwise.
    for limit in [0, 1, 4, 200, 1000] {
        assert!(!aborts(limit, limit), "{limit}");
        assert!(aborts(limit, limit + 1), "{limit}");
    }
}

#[test]
fn atomic_operations_have_their_order() {
    // The order is the end of a line that doesn't say where it is from.
    let text = text_of(&all_modules("orders", &["--no-debug-info"]));
    let is_atomic = |line: &&str| {
        [" atomic ", "atomicrmw ", "cmpxchg "]
            .iter()
            .any(|word| line.contains(word))
            && !line.contains('"')
    };
    let mut orders = std::collections::BTreeSet::new();
    for line in text.lines().filter(is_atomic) {
        let line = line.split(", align").next().unwrap();
        let words: Vec<&str> = line.split_whitespace().rev().collect();
        let count = if line.contains("cmpxchg") { 2 } else { 1 };
        let kind = ["load", "store", "atomicrmw", "cmpxchg"]
            .iter()
            .find(|it| words.contains(*it))
            .unwrap();
        orders.insert(format!("{kind} {}", words[..count].join(" ")));
    }
    let fences: Vec<&str> = text
        .lines()
        .filter(|line| line.trim_start().starts_with("fence"))
        .collect();
    let weak = [
        "atomicrmw monotonic",
        "cmpxchg monotonic monotonic",
        "load monotonic",
        "store monotonic",
    ];
    let strong = [
        "atomicrmw acq_rel",
        "atomicrmw seq_cst",
        "cmpxchg acquire acq_rel",
        "cmpxchg seq_cst seq_cst",
        "load acquire",
        "load seq_cst",
        "store release",
        "store seq_cst",
    ];
    if cfg!(feature = "weak-atomics") {
        assert!(orders.iter().eq(weak.iter()), "{orders:?}");
        assert!(fences.is_empty());
    } else {
        assert!(orders.iter().eq(strong.iter()), "{orders:?}");
        assert!(
            fences.len() > 1 && fences.iter().all(|line| *line == "  fence seq_cst"),
            "{fences:?}"
        );
    }
}

#[test]
fn the_version_tells_of_weak_atomics() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_translate"))
        .arg("--version")
        .output();
    let text = String::from_utf8(output.unwrap().stdout).unwrap();
    let variant = if cfg!(feature = "weak-atomics") {
        " weak-atomics"
    } else {
        ""
    };
    assert_eq!(
        text,
        format!("translate {}{variant}\n", env!("CARGO_PKG_VERSION"))
    );
}

/// A static of this many bytes that are all the same, as the line that defines it.
fn static_of(size: u64, byte: u128) -> String {
    let mut own = Crate::new("app");
    let terms = [term::array(ty::u8(), size)];
    let initial = initial::repeat(ty::term(0), size, initial::scalar(ty::u8(), byte));
    let bytes = own.statics("BYTES", &terms, ty::term(0), initial, false);
    let mut it = Builder::new(&[], ty::u8());
    let at = it.set(ty::raw(), rvalue::static_pointer(bytes));
    it.set(
        ty::raw(),
        rvalue::intrinsic(intrinsic::black_box(ty::raw()), &[at]),
    );
    own.function("main", it.give(constant(ty::u8(), 0)));
    let name = format!("emitted-static-{size}-{byte}");
    let text = text_of(&modules(&name, "app", &[own.file()]));
    let line = text
        .lines()
        .find(|line| line.contains("BYTES") && line.contains(" = hidden "));
    line.expect("the program has the static").to_string()
}

/// A file has all bytes of a constant, and only the size of a variable that starts as zeros.
#[test]
fn large_zeros_take_no_room() {
    let large = static_of(1 << 20, 0);
    assert!(
        large.contains(" global <{ [1048576 x i8] }> <{ [1048576 x i8] zeroinitializer }>"),
        "{large}"
    );
    let less = static_of((1 << 20) - 1, 0);
    assert!(less.contains(" constant <{ [1048575 x i8] }> "), "{less}");
    // What isn't zero has to be in the file, and nobody may write to it.
    let ones = static_of(1 << 20, 1);
    assert!(
        ones.contains(" constant <{ [4096 x i8], "),
        "{}",
        &ones[..200]
    );
    // Nothing here is written for each byte.
    assert!(static_of(1984 << 20, 0).len() < 300);
}

/// LLVM may leave out the frame of a function whose last call gives its own result. It may not do that where something is still to be
/// computed of what a call gives, since then an endless recursion would be an endless loop.
#[test]
fn a_call_keeps_its_caller_only_if_its_value_is_used() {
    let mut own = Crate::new("app");
    let (word, tag) = (ty::u64(), ty::u8());
    let callee = own.function(
        "callee",
        Builder::new(&[], word.clone()).give(constant(word.clone(), 5)),
    );
    let mut same = Builder::new(&[], word.clone());
    let value = same.call(word.clone(), function(callee, &[]), &[]);
    let copied = same.set(word.clone(), rvalue::operand(value));
    let same = own.function("same", same.give(copied));
    let mut other = Builder::new(&[], word.clone());
    let value = other.call(word.clone(), function(callee, &[]), &[]);
    let one = constant(word.clone(), 1);
    let sum = other.set(
        word.clone(),
        rvalue::binary(binary::add(WRAPPING), word.clone(), value, one),
    );
    let other = own.function("other", other.give(sum));
    let mut it = Builder::new(&[], tag.clone());
    for id in [same, other] {
        it.call(word.clone(), function(id, &[]), &[]);
    }
    own.function("main", it.give(constant(tag, 0)));
    let text = text_of(&modules("emitted-last-calls", "app", &[own.file()]));
    let calls_in = |name: &str| {
        let start = text.lines().skip_while(|line| {
            !(line.starts_with("define") && line.contains(&format!("app::{name}\"")))
        });
        let body = start.take_while(|line| *line != "}");
        body.filter(|line| line.contains("app::callee"))
            .collect::<Vec<_>>()
    };
    let (same, other) = (calls_in("same"), calls_in("other"));
    assert_eq!((same.len(), other.len()), (1, 1), "{text}");
    assert!(!same[0].contains("notail"), "{}", same[0]);
    assert!(other[0].contains("= notail call "), "{}", other[0]);
}
