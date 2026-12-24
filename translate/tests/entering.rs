//! What a file has to say for C to call the program, and what the program then has for that.

mod support;

use std::num::NonZeroUsize;
use std::sync::Mutex;
use support::bodies::{Crate, Crossing, Function, Impl, role};
use support::build::Builder;
use support::encode::{constant, from_table, function, id, method, rvalue, term, ty};
use support::{apple_clang, folder, write_files};
use translate::{Sources, Variadics};

/// All modules of the program or library `app`, which has these crates, or what is wrong with it.
fn try_translate(name: &str, crates: &[&Crate], is_library: bool) -> Result<String, String> {
    let files: Vec<Vec<u8>> = crates.iter().map(|own| own.file()).collect();
    let sources = Sources {
        target: &translate::target::AARCH64_MACOS,
        crate_name: "app",
        is_library,
        paths: &write_files(&folder(&format!("entering-{name}")), &files),
        variadics: &Variadics::new(),
        has_debug_info: false,
        sanitizer: None,
        keeps_frames: false,
    };
    let text = Mutex::new(String::new());
    let result = translate::translate(sources, NonZeroUsize::MIN, |module| {
        text.lock().unwrap().push_str(&module.text);
        Ok(())
    });
    result.map_err(|problems| problems.join("\n"))?;
    Ok(text.into_inner().unwrap())
}

fn translated(name: &str, crates: &[&Crate], is_library: bool) -> String {
    let result = try_translate(name, crates, is_library);
    result.unwrap_or_else(|said| panic!("{name}: {said}"))
}

/// Expects exactly this to be said of a program or library.
fn refuses(name: &str, own: &Crate, is_library: bool, expected: &[String]) {
    let said = try_translate(name, &[own], is_library).expect_err(name);
    assert_eq!(said, expected.join("\n"), "{name}");
}

/// Adds the `main` of a program.
fn with_main(own: &mut Crate) {
    own.function("main", number(0));
}

/// A function that gives this number.
fn number(number: u64) -> Function {
    Builder::new(&[], ty::u8()).give(constant(ty::u8(), number))
}

/// Adds a function that C can call by this name, if it has one.
fn enter(own: &mut Crate, name: &str, function: Function, symbol: Option<&str>) {
    let path = own.path(name);
    own.record(&path, &Crossing::entry(&path, &function, symbol).record());
    own.function(name, function);
}

/// The lines of a definition whose first line has this.
fn definition<'a>(text: &'a str, part: &str) -> Vec<&'a str> {
    let mut lines = text.lines();
    let first = lines.find(|line| line.starts_with("define ") && line.contains(part));
    let first = first.unwrap_or_else(|| panic!("no definition has {part}:\n{text}"));
    let rest = lines.take_while(|line| *line != "}");
    [first].into_iter().chain(rest).collect()
}

/// The line that defines a global.
fn global<'a>(text: &'a str, start: &str) -> &'a str {
    let mut lines = text.lines();
    let found = lines.find(|line| line.starts_with(start) && !line.contains(" external "));
    found.unwrap_or_else(|| panic!("no line starts with {start}:\n{text}"))
}

/// Nothing in the program calls these functions, so only their records say that C does.
#[test]
fn functions_that_only_c_calls() {
    let names = ["h", "c", "a", "f", "b", "g", "e", "d"];
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut own = Crate::new("app");
        for name in names {
            let path = own.path(name);
            let mut record = Crossing::entry(&path, &number(1), Some(name)).record();
            change(&mut record);
            own.record(&path, &record);
            own.function(name, number(1));
        }
        with_main(&mut own);
        own
    };
    let text = translated("exports", &[&with(&|_| {})], false);
    for name in names {
        // The linker finds it, and the runtime makes the thread ready before anything else.
        let lines = definition(&text, &format!(" @{name}("));
        assert!(
            lines[0].starts_with(&format!("define zeroext i8 @{name}() ")),
            "{text}"
        );
        let first = lines[1..].iter().find(|line| !line.contains(" = alloca "));
        let wanted = " = call ptr @rattle_enter(ptr @rattle_program)";
        assert!(first.unwrap().ends_with(wanted), "{lines:?}");
    }

    // Each problem is there, and always in the same order.
    let mut wanted: Vec<String> = Vec::new();
    for name in names {
        let length = Crossing::entry(&format!("app::{name}"), &number(1), Some(name))
            .record()
            .len();
        wanted.push(format!(
            "in `app::{name}`: the record of how it crosses to C is damaged: the record of the file changed since it \
             was written, at byte {length}"
        ));
    }
    wanted.sort();
    let damaged = with(&|record| *record.last_mut().unwrap() ^= 1);
    refuses("damaged", &damaged, false, &wanted);
}

#[test]
fn names_that_c_can_not_call() {
    let needed = |name: &str| {
        format!(
            "in `app::own`: it can't be exported as `{name}`, since the runtime needs the function that has this name"
        )
    };
    let refuses_name = |symbol: &str, is_library: bool, said: String| {
        let mut own = Crate::new("app");
        enter(&mut own, "own", number(1), Some(symbol));
        if !is_library {
            with_main(&mut own);
        }
        refuses("name", &own, is_library, &[said]);
    };
    // The runtime's own, one that it calls, one that only LLVM does, and one as the linker has it.
    for name in ["rattle_enter", "close", "exit", "fmod", "memmove"] {
        for is_library in [false, true] {
            refuses_name(name, is_library, needed(name));
            refuses_name(&format!("\u{1}_{name}"), is_library, needed(name));
        }
    }
    refuses_name("main", false, needed("main"));
    for name in ["", "llvm.sqrt.f64", "a\0b"] {
        let said = format!("in `app::own`: C can't have a function with the name {name:?}");
        refuses_name(name, false, said);
    }

    // C has the `main` of a library, but one may be the program's own.
    let mut own = Crate::new("app");
    enter(&mut own, "own", number(1), Some("main"));
    let text = translated("own-main", &[&own], true);
    definition(&text, " @main(");

    let mut own = Crate::new("app");
    for name in ["c", "a", "b"] {
        enter(&mut own, name, number(1), Some("same"));
    }
    enter(&mut own, "d", number(1), Some("other"));
    let said = "`app::a` and `app::b` and `app::c` are all exported as `same`";
    refuses("repeated", &own, true, &[said.into()]);
}

/// A crate can declare what another one exports, as `tests/ffi/library` does.
#[test]
fn an_export_that_the_program_imports() {
    let mut own = Crate::new("app");
    enter(&mut own, "own", number(1), Some("shared name"));
    let mut import = Crossing::import("app::theirs", &[], ty::u8());
    import.symbol = Some("shared name".into());
    own.cross(&import);
    let mut calls = Builder::new(&[], ty::u8());
    let result = calls.call(ty::u8(), function(id("app::theirs"), &[]), &[]);
    let calls = calls.give(result);
    own.function("main", calls);
    let text = translated("own-import", &[&own], false);
    assert!(!text.contains("declare void @\"shared name\""), "{text}");
    let caller = definition(&text, ".app::theirs\"").join("\n");
    assert!(
        caller.contains("call i8 @\"shared name\"() nobuiltin"),
        "{caller}"
    );
    // LLVM would refuse a module that declares what it defines.
    let file = folder("entering-own-import-ir").join("app.ll");
    std::fs::write(&file, &text).unwrap();
    let mut clang = apple_clang();
    clang.arg("-c").arg(&file).arg("-o");
    support::compile(clang.arg(file.with_extension("o")));
}

/// What the runtime does for a thread that C has started depends on this.
#[test]
fn what_the_runtime_is_told() {
    let locals = |own: &mut Crate, it: &mut Builder| {
        let aligned = [term::array(ty::u64(), 3)];
        for (name, terms, own_ty) in [
            ("BYTE", &[][..], ty::u8()),
            ("LIST", &aligned[..], ty::term(0)),
            ("NOTHING", &[][..], ty::unit()),
        ] {
            let local = own.thread_local(name, terms, own_ty);
            it.set(ty::raw(), rvalue::thread_local_pointer(local));
        }
        // Nothing uses this one, so the program doesn't have it.
        own.thread_local("UNUSED", &[], ty::u64());
    };
    let mut own = Crate::new("app");
    let mut uses = Builder::new(&[], ty::u8());
    locals(&mut own, &mut uses);
    enter(
        &mut own,
        "own",
        uses.give(constant(ty::u8(), 1)),
        Some("own"),
    );
    let text = translated("no-end", &[&own], true);
    assert!(!text.contains("rattle_main"), "{text}");
    let program = "@rattle_program = hidden constant { ptr, ptr, i8 } ";
    assert_eq!(
        global(&text, "@rattle_program = "),
        format!("{program}{{ ptr null, ptr @rattle_clear_locals, i8 1 }}, align 8")
    );
    // Each thread local is cleared, with all of its bytes.
    let clearing = definition(&text, " @rattle_clear_locals(").join("\n");
    for name in ["BYTE", "LIST", "NOTHING"] {
        let line = text
            .lines()
            .find(|line| line.contains(&format!(".app::{name}\" = hidden thread_local global [")))
            .unwrap();
        let (symbol, rest) = line.split_once(" = ").unwrap();
        let size = rest.split_once('[').unwrap().1.split_once(' ').unwrap().0;
        let align = rest.rsplit_once(' ').unwrap().1;
        let address = format!(" = call ptr @llvm.threadlocal.address.p0(ptr {symbol})\n");
        let (before, after) = clearing.split_once(&address).unwrap();
        let local = before.rsplit_once(' ').unwrap().1;
        assert!(
            after.starts_with(&format!(
                "  call void @llvm.memset.p0.i64(ptr align {align} {local}, i8 0, i64 {size}, i1 false)"
            )),
            "{clearing}"
        );
    }
    assert_eq!(clearing.matches("memset").count(), 3, "{clearing}");
    assert!(!text.contains("UNUSED"), "{text}");

    // The library's function that ends a thread is there though nothing calls it.
    let nothing = Builder::new(&[], ty::unit()).give(constant(ty::unit(), 0));
    let end = Crossing {
        role: role::THREAD_END,
        ..Crossing::entry("app::end", &nothing, None)
    };
    own.record("app::end", &end.record());
    own.function("end", nothing);
    let symbol = |text: &str| {
        let first = definition(text, ".app::end\"")[0];
        let symbol = &first[first.find('@').unwrap()..first.find("()").unwrap()];
        assert!(first.starts_with("define hidden void @"), "{first}");
        symbol.to_string()
    };
    let text = translated("end", &[&own], true);
    assert_eq!(
        global(&text, "@rattle_program = "),
        format!(
            "{program}{{ ptr {}, ptr @rattle_clear_locals, i8 1 }}, align 8",
            symbol(&text)
        )
    );

    // A program with a `main` says so. One that C never calls has none of this.
    with_main(&mut own);
    let text = translated("end-main", &[&own], false);
    assert!(
        global(&text, "@rattle_program = ").ends_with(", i8 0 }, align 8"),
        "{text}"
    );
    let mut own = Crate::new("app");
    own.record("app::end", &end.record());
    own.function(
        "end",
        Builder::new(&[], ty::unit()).give(constant(ty::unit(), 0)),
    );
    with_main(&mut own);
    let text = translated("not-called", &[&own], false);
    assert!(
        !text.contains("rattle_program")
            && !text.contains("rattle_clear_locals")
            && !text.contains("app::end"),
        "{text}"
    );
}

/// The translator only comes to this thread local once it knows which methods the tables need.
#[test]
fn a_thread_local_that_only_a_table_leads_to() {
    let mut own = Crate::new("app");
    let local = own.thread_local("LATE", &[], ty::u64());
    let mut uses = Builder::new(&[], ty::u64());
    uses.set(ty::raw(), rvalue::thread_local_pointer(local));
    let uses = own.function("method", uses.give(constant(ty::u64(), 1)));
    let shape = own.id("Shape");
    let circle = Impl {
        trait_id: shape,
        methods: vec![(uses, vec![])],
        ..Impl::default()
    };
    let circle = own.implement("circle", circle);
    let mut calls = Builder::new(&[], ty::u8());
    let witness = calls.term(term::witness(circle, &[]));
    let table = calls.set(ty::non_null(), rvalue::table_pointer(witness));
    calls.call(ty::u64(), method(from_table(table), shape, 0, &[]), &[]);
    enter(
        &mut own,
        "own",
        calls.give(constant(ty::u8(), 1)),
        Some("own"),
    );
    let text = translated("late-local", &[&own], true);
    let clearing = definition(&text, " @rattle_clear_locals(").join("\n");
    assert!(clearing.contains(".app::LATE\")"), "{clearing}");
    assert_eq!(clearing.matches("memset").count(), 1, "{clearing}");
}

#[test]
fn libraries_and_programs() {
    let mut own = Crate::new("app");
    let said = "the library exports no function that C could call";
    own.function("own", number(1));
    refuses("no-exports", &own, true, &[said.into()]);
    let said = "the crate `app` has no `main` that starts the program";
    refuses("no-main", &own, false, &[said.into()]);
    with_main(&mut own);
    let said = "the crate `app` has a `main`, so it can't be a library";
    refuses("library-with-main", &own, true, &[said.into()]);

    // A library exports the functions of all its crates.
    let (mut own, mut other) = (Crate::new("app"), Crate::new("other"));
    enter(&mut own, "own", number(1), Some("own"));
    enter(&mut other, "own", number(2), Some("other"));
    let text = translated("two-crates", &[&own, &other], true);
    definition(&text, " @own(");
    definition(&text, " @other(");
    let said = try_translate("other-crate", &[&other], true).unwrap_err();
    assert_eq!(said, "no file is of the crate `app`");
}
