//! How the program calls C and C calls it, and what a file has to say for that.

mod support;

use std::fs;
use std::num::NonZeroUsize;
use support::batch::{Batch, Random, Record};
use support::bodies::{Crate, Crossing, Function, role, with_checksum};
use support::build::Builder;
use support::encode::{
    COMPARE_BYTES, Code, constant, copy, function, id, indirect_c, initial, node, rvalue,
    statement, term, ty,
};
use support::forms::{forms, structure};
use support::ir::{Call, calls_in, definition_in, flat, structs_in};
use support::shapes::{LANES, shapes};
use support::{apple_clang, compile, folder, modules, objects, text_of, write_files};
use translate::{Sources, Variadics};

/// All modules of the program `app`, one after the other, or what is wrong with it.
fn try_translate(name: &str, own: &Crate, variadics: &[(&str, usize)]) -> Result<String, String> {
    let paths = write_files(&folder(&format!("crossing-{name}")), &[own.file()]);
    let own = variadics
        .iter()
        .map(|(name, count)| (name.to_string(), *count));
    let sources = Sources {
        target: &translate::target::AARCH64_MACOS,
        crate_name: "app",
        is_library: false,
        paths: &paths,
        variadics: &Variadics::from_iter(own),
        has_debug_info: true,
        sanitizer: None,
        keeps_frames: false,
    };
    let text = std::sync::Mutex::new(String::new());
    let one = NonZeroUsize::MIN;
    let result = translate::translate(sources, one, |module| {
        text.lock().unwrap().push_str(&module.text);
        Ok(())
    });
    result.map_err(|problems| problems.join("\n"))?;
    Ok(text.into_inner().unwrap())
}

fn translated(name: &str, own: &Crate, variadics: &[(&str, usize)]) -> String {
    try_translate(name, own, variadics).unwrap_or_else(|said| panic!("{name}: {said}"))
}

/// Expects the program to be refused for what a function has, with all of this said.
fn refuses(name: &str, own: &Crate, expected: &[&str]) {
    let said = try_translate(name, own, &[]).expect_err(name);
    for part in expected {
        assert!(said.contains(part), "{name}: `{part}` isn't in:\n{said}");
    }
}

/// Adds a `main` that starts like this.
fn with_main(own: &mut Crate, start: impl FnOnce(&mut Builder)) {
    let mut main = Builder::new(&[], ty::u8());
    start(&mut main);
    own.function("main", main.done());
}

/// Adds a `main` that calls the function with this path, with a value of each of its parameters that nothing has set.
fn call_all(own: &mut Crate, all: &[Crossing]) {
    with_main(own, |main| {
        for crossing in all {
            call(main, id(&crossing.path), &crossing.header);
        }
    });
}

fn call(it: &mut Builder, callee: u64, header: &Function) {
    // The types that the header has as terms become terms here.
    let first = it.function.terms.len() as u32;
    header.terms.iter().for_each(|term| {
        it.term(term.clone());
    });
    let own = |ty: &Code| match ty.0[..] {
        [9, index] => ty::term(first + u32::from(index)),
        _ => ty.clone(),
    };
    let operands: Vec<Code> = header
        .parameters
        .iter()
        .map(|ty| copy(it.variable(own(ty))))
        .collect();
    it.call(own(&header.result), function(callee, &[]), &operands);
}

// ---- The types of what crosses

/// Compiles C code to IR, as a program that is linked with ours would have it.
fn ir_of_clang(name: &str, code: &str) -> String {
    let folder = folder(&format!("crossing-{name}-c"));
    let (source, output) = (folder.join("code.c"), folder.join("code.ll"));
    let start = "#include <stdint.h>\n#include <stddef.h>\n#define PASTE(a, b) a##b\n#define NAME(a, b) PASTE(a, b)\n#define ENUM(name) NAME(name, __COUNTER__)\n";
    fs::write(&source, format!("{start}{code}")).unwrap();
    let mut command = apple_clang();
    command.args(["-std=c23", "-O2", "-S", "-emit-llvm", "-o"]);
    compile(command.arg(&output).arg(&source));
    fs::read_to_string(&output).unwrap()
}

/// How clang calls a function, but with a `bool` that is passed as its whole byte, which is in the same place. That is how it is
/// passed here: LLVM would believe that the byte of an `i1` has no other bits.
fn with_bytes(mut call: Call) -> Call {
    for ty in &mut call.arguments {
        if let Some(attributes) = ty
            .strip_prefix("i1")
            .filter(|it| !it.starts_with(char::is_numeric))
        {
            *ty = format!("i8{attributes}");
        }
    }
    call
}

#[test]
fn types_are_those_of_clang() {
    let mut own = Crate::new("app");
    let forms = forms(&mut own);
    let (mut code, mut all) = (String::new(), Vec::new());
    for (number, (c, ty)) in forms.iter().enumerate() {
        code += &format!(
            "typedef {c} T{number};\nvoid takes{number}(T{number});\nT{number} gives{number}(void);\n\
             void call{number}(T{number} *it) {{ takes{number}(*it); *it = gives{number}(); }}\n"
        );
        let mut takes = Crossing::import(&format!("takes{number}"), &[ty::term(0)], ty::unit());
        takes.header.terms = vec![ty.clone()];
        let mut gives = Crossing::import(&format!("gives{number}"), &[], ty::term(0));
        gives.header.terms = vec![ty.clone()];
        all.extend([takes, gives]);
    }
    all.iter().for_each(|crossing| {
        own.cross(crossing);
    });
    call_all(&mut own, &all);
    let (ours, clang) = (translated("types", &own, &[]), ir_of_clang("types", &code));
    let structs = structs_in(&clang);
    for (number, (c, _)) in forms.iter().enumerate() {
        let of = |text: &str, name: &str| -> Call {
            let all = calls_in(text, &format!("{name}{number}"));
            let [only] = &all[..] else {
                panic!("{c}: {} calls of {name}{number}", all.len())
            };
            only.clone()
        };
        assert_eq!(of(&ours, "takes"), with_bytes(of(&clang, "takes")), "{c}");
        let (own, wanted) = (of(&ours, "gives"), of(&clang, "gives"));
        assert_eq!(own.arguments, wanted.arguments, "{c} as a result");
        // Clang gives a struct of floats as itself, and one of pointers as words. Those are in the same registers.
        let [own, wanted] = [own, wanted].map(|call| flat(&call.result, &structs));
        assert_eq!(own, wanted, "{c} as a result");
    }
    assert!(forms.len() > 60, "only {} types", forms.len());
}

/// What C calls has the types that C's own function would have.
#[test]
fn entries_have_the_types_of_clang() {
    let mut own = Crate::new("app");
    let forms = forms(&mut own);
    let (mut code, mut functions) = (String::new(), Vec::new());
    for (number, (c, ty)) in forms.iter().enumerate() {
        code += &format!(
            "typedef {c} T{number};\nT{number} same{number}(T{number} it) {{ return it; }}\n"
        );
        let mut same = Builder::new(&[ty::term(0)], ty::term(0));
        same.function.terms = vec![ty.clone()];
        functions.push(own.function(&format!("same{number}"), same.give(copy(0))));
    }
    with_main(&mut own, |main| {
        for function in functions {
            main.set(ty::non_null(), rvalue::c_function_pointer(function));
        }
    });
    let (ours, clang) = (
        translated("entries", &own, &[]),
        ir_of_clang("entries", &code),
    );
    let structs = structs_in(&clang);
    for (number, (c, _)) in forms.iter().enumerate() {
        let own = definition_in(&ours, &format!("app::same{number}::entry\""));
        let wanted = definition_in(&clang, &format!("@same{number}("));
        let types = |call: &Call| -> Vec<String> {
            // Nothing here depends on whether C has widened what it gives.
            let own = call.arguments.iter();
            own.map(|it| {
                it.trim_end_matches(" signext")
                    .trim_end_matches(" zeroext")
                    .to_string()
            })
            .collect()
        };
        assert_eq!(types(&own), types(&with_bytes(wanted.clone())), "{c}");
        let widens = |call: &Call| {
            call.result
                .split(' ')
                .find(|word| word.ends_with("ext"))
                .map(str::to_string)
        };
        assert_eq!(widens(&own), widens(&wanted), "{c} as a result");
        let [own, wanted] = [own, wanted].map(|call| flat(&call.result, &structs));
        assert_eq!(own, wanted, "{c} as a result");
    }
}

// ---- Functions that take any number of arguments

#[test]
fn arguments_with_no_names_are_those_of_clang() {
    let mut own = Crate::new("app");
    let all = forms(&mut own);
    let is_whole = |c: &str| !["struct {}", "struct { float a[0]; }"].contains(&c);
    let kept: Vec<_> = all.into_iter().filter(|(c, _)| is_whole(c)).collect();
    let (mut code, mut imports) = (
        String::from("int any(int, ...);\nint none(...);\n"),
        Vec::new(),
    );
    for (number, (c, ty)) in kept.iter().enumerate() {
        code += &format!(
            "typedef {c} T{number};\nvoid call{number}(T{number} *it) {{ any(1, *it, 2.0, *it); }}\n"
        );
        let mut import = Crossing::import(
            &format!("any{number}"),
            &[ty::i32(), ty::term(0), ty::f64(), ty::term(0)],
            ty::i32(),
        );
        import.header.terms = vec![ty.clone()];
        import.symbol = Some("any".into());
        imports.push(import);
    }
    code += "void last(float it) { none(it); any(3); }\n";
    let mut none = Crossing::import("none", &[ty::f32()], ty::i32());
    none.path = "app::none".into();
    let mut only = Crossing::import("only", &[ty::i32()], ty::i32());
    only.symbol = Some("any".into());
    imports.push(only);
    imports.push(none);
    imports.iter().for_each(|crossing| {
        own.cross(crossing);
    });
    call_all(&mut own, &imports);
    let ours = translated("unnamed", &own, &[("any", 1), ("none", 0)]);
    let clang = ir_of_clang("unnamed", &code);
    for (name, count) in [("any", kept.len() + 1), ("none", 1)] {
        // Each function is in a module by its hash, so the calls aren't in the order of the types.
        let sorted = |text: &str| {
            let mut all: Vec<String> = calls_in(text, name)
                .iter()
                .map(|call| format!("{call:?}"))
                .collect();
            all.sort();
            all
        };
        assert_eq!(sorted(&ours), sorted(&clang));
        assert_eq!(sorted(&ours).len(), count);
    }
    // LLVM only puts the others on the stack if it is told where they start.
    assert_eq!(
        ours.matches("call i32 (i32, ...) @any(").count(),
        kept.len() + 1
    );
    assert!(ours.contains("call i32 (...) @none(double "));
}

/// The import of a function that prints, whose name in C is this.
fn printing(symbol: &str) -> Crossing {
    let mut import = Crossing::import("app::print", &[ty::raw(), ty::i32()], ty::i32());
    import.symbol = Some(symbol.into());
    import
}

fn app_that_calls(import: &Crossing) -> Crate {
    let mut own = Crate::new("app");
    own.cross(import);
    call_all(&mut own, std::slice::from_ref(import));
    own
}

#[test]
fn a_function_of_many_arguments_that_is_not_listed() {
    let names = [
        "printf",
        "snprintf",
        "my_printf",
        "wscanf_l",
        "__sprintf_chk",
        "open",
        "openat",
        "fcntl",
        "ioctl",
        "open$NOCANCEL",
        "\u{1}_fcntl$NOCANCEL",
    ];
    for (number, name) in names.into_iter().enumerate() {
        let said = format!(
            "`{}` takes any number of arguments",
            name.trim_start_matches("\u{1}_").split('$').next().unwrap()
        );
        refuses(
            &format!("unlisted{number}"),
            &app_that_calls(&printing(name)),
            &["in `app::print`", &said],
        );
    }
    // These take a list in place of the arguments, or only have a similar name.
    for (number, name) in [
        "vprintf",
        "vsnprintf_l",
        "__vsnprintf_chk",
        "my_vfprintf",
        "printf_init",
        "reopen",
        "open_file",
    ]
    .into_iter()
    .enumerate()
    {
        translated(
            &format!("listed{number}"),
            &app_that_calls(&printing(name)),
            &[],
        );
    }
}

#[test]
fn a_function_of_many_arguments_that_is_listed() {
    // The versions of a function have the same arguments.
    for (number, (symbol, written)) in [
        ("open", "@open"),
        ("open$NOCANCEL", "@open$NOCANCEL"),
        ("\u{1}_open", "@\"\\01_open\""),
    ]
    .into_iter()
    .enumerate()
    {
        let text = translated(
            &format!("names{number}"),
            &app_that_calls(&printing(symbol)),
            &[("open", 1)],
        );
        assert!(
            text.contains(&format!("call i32 (ptr, ...) {written}(ptr ")),
            "{text}"
        );
    }
    let own = app_that_calls(&printing("printf"));
    let said = try_translate("too-few", &own, &[("printf", 3)]).unwrap_err();
    assert_eq!(
        said,
        "in `app::print`: `@printf` is given 2 arguments, but 3 of its own have names"
    );
}

/// The type of a pointer doesn't say how many arguments have names, so a call by it would be wrong.
#[test]
fn a_pointer_to_a_function_of_many_arguments() {
    let mut own = Crate::new("app");
    own.cross(&printing("printf"));
    with_main(&mut own, |main| {
        main.set(ty::non_null(), rvalue::c_function_pointer(id("app::print")));
    });
    let said = try_translate("many-pointer", &own, &[("printf", 1)]).unwrap_err();
    assert_eq!(
        said,
        "in `app::main`: a pointer to `@printf` isn't supported, since that takes any number of arguments"
    );
}

// ---- Names

#[test]
fn names_that_llvm_would_read_as_something_else() {
    let names = [
        ("plain_1.$x", "@plain_1.$x"),
        ("1st", "@\"1st\""),
        ("a-b", "@\"a-b\""),
        ("a\"b\\c@d", "@\"a\\22b\\5Cc@d\""),
        ("\u{1}raw", "@\"\\01raw\""),
        ("caf\u{e9}", "@\"caf\\C3\\A9\""),
    ];
    let mut own = Crate::new("app");
    let imports = names.map(|(name, _)| {
        let mut import =
            Crossing::import(&format!("app::{}", name.escape_unicode()), &[], ty::u8());
        import.symbol = Some(name.into());
        own.cross(&import);
        import
    });
    call_all(&mut own, &imports);
    let text = translated("names", &own, &[]);
    for (name, written) in names {
        assert!(
            text.contains(&format!("\ndeclare void {written}(...)\n")),
            "{name:?}"
        );
        assert!(
            text.contains(&format!("= call i8 {written}() nobuiltin, !dbg !")),
            "{name:?}"
        );
    }
    let (source, output) = (
        folder("crossing-names-ll").join("names.ll"),
        folder("crossing-names-o").join("names.o"),
    );
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    let first = text.split("target triple").nth(1).unwrap();
    fs::write(&source, format!("target triple{first}")).unwrap();
    compile(
        apple_clang()
            .args(["-O1", "-c", "-o"])
            .arg(output)
            .arg(&source),
    );

    for (number, name) in ["", "a\0b", "llvm.trap"].into_iter().enumerate() {
        let said = format!("C can't have a function with the name {name:?}");
        refuses(
            &format!("name{number}"),
            &app_that_calls(&printing(name)),
            &["in `app::print`", &said],
        );
    }
}

/// One function of C may be imported with several types, as the one that sends Objective-C's messages is.
#[test]
fn one_function_with_many_types() {
    let mut own = Crate::new("app");
    let types = [
        vec![],
        vec![ty::u64()],
        vec![ty::f64()],
        vec![ty::f32(), ty::u8()],
    ];
    let imports: Vec<Crossing> = types
        .iter()
        .enumerate()
        .map(|(number, parameters)| {
            let mut import = Crossing::import(&format!("app::send{number}"), parameters, ty::raw());
            import.symbol = Some("objc_msgSend".into());
            own.cross(&import);
            import
        })
        .collect();
    call_all(&mut own, &imports);
    let text = translated("many-types", &own, &[]);
    let mut lists: Vec<Vec<String>> = calls_in(&text, "objc_msgSend")
        .into_iter()
        .map(|call| call.arguments)
        .collect();
    lists.sort();
    let wanted: [&[&str]; 4] = [&[], &["double"], &["float", "i8 zeroext"], &["i64"]];
    assert_eq!(lists, wanted);
    // If the declaration had one of the types, LLVM could change the other calls to that.
    let declared = text
        .lines()
        .filter(|line| line.starts_with("declare ") && line.contains("@objc_msgSend"));
    assert!(declared.clone().count() > 0);
    assert!(
        declared
            .clone()
            .all(|line| line == "declare void @objc_msgSend(...)")
    );
}

/// The translator calls this one itself, by the types that it has in C.
#[test]
fn a_function_that_other_code_needs_too() {
    let mut own = Crate::new("app");
    let types = [ty::raw(), ty::raw(), ty::usize()];
    let mut import = Crossing::import("app::compare", &types, ty::i32());
    import.symbol = Some("memcmp".into());
    own.cross(&import);
    let mut both = Builder::new(&types, ty::i8());
    let order = both.variable(ty::i8());
    let operands = [copy(0), copy(1), copy(2)];
    both.add(statement::bulk(order, COMPARE_BYTES, &operands));
    let compare = support::encode::import("app::compare");
    both.call(ty::i32(), function(compare, &[]), &operands);
    let both = own.function("both", both.give(copy(order)));
    with_main(&mut own, |main| {
        main.set(
            ty::non_null(),
            rvalue::function_pointer(function(both, &[])),
        );
    });
    let modules = modules("crossing-both", "app", &[own.file()]);
    // One is what comparing bytes becomes, and the other is the import's.
    assert_eq!(calls_in(&text_of(&modules), "memcmp").len(), 2);
    objects(
        &folder("crossing-both-objects"),
        &modules,
        apple_clang,
        "-O1",
    );
}

// ---- Records

/// An import that takes a number and a slice.
fn healthy() -> (Crate, Crossing) {
    let mut own = Crate::new("app");
    let slice = own.slice("core::slice::RefSlice");
    let mut import = Crossing::import("app::import", &[ty::u16(), ty::term(0)], ty::u8());
    import.header.terms = vec![term::named(slice, &[])];
    import.symbol = Some("callee".into());
    import.slices = vec![false, true];
    (own, import)
}

/// The program that calls the import, with these bytes for its record.
fn with_record(record: &[u8]) -> Crate {
    let (mut own, import) = healthy();
    own.record(&import.path, record);
    own.forward(&import);
    call_all(&mut own, std::slice::from_ref(&import));
    own
}

#[test]
fn a_record_with_a_changed_byte() {
    let record = healthy().1.record();
    let text = translated("record", &with_record(&record), &[]);
    let [call] = &calls_in(&text, "callee")[..] else {
        panic!("{text}")
    };
    assert_eq!(call.arguments, ["i16 zeroext", "ptr", "i64"]);
    for at in 0..record.len() {
        for bit in [0, 7] {
            let mut changed = record.clone();
            changed[at] ^= 1 << bit;
            let said = if at < 8 {
                "it calls C, but no record says how"
            } else {
                "is damaged: the record of the file changed"
            };
            refuses(
                "record-changed",
                &with_record(&changed),
                &["in `app::import`: ", said],
            );
        }
    }
    for length in [0, 7, 8, 9, 15, 16, record.len() - 1] {
        refuses(
            "record-short",
            &with_record(&record[..length]),
            &["in `app::import`: "],
        );
    }
}

#[test]
fn a_record_that_makes_no_sense() {
    let damaged = |name: &str, change: &dyn Fn(&mut Crossing), said: &str| {
        let (_, mut import) = healthy();
        change(&mut import);
        // The id is still that of the function.
        let mut record = import.record();
        record[..8].copy_from_slice(&id("app::import").to_le_bytes());
        refuses(
            name,
            &with_record(&record),
            &[
                "in `app::import`: the record of how it crosses to C is damaged: ",
                said,
            ],
        );
    };
    for role in [5, 6, 255] {
        damaged(
            "role",
            &|it| it.role = role,
            &format!("there is no role {role}"),
        );
    }
    damaged(
        "other",
        &|it| it.path = "app::other".into(),
        "it is that of `app::other`",
    );
    damaged(
        "unnamed",
        &|it| it.symbol = None,
        "it doesn't name the function that is called",
    );
    damaged(
        "few-slices",
        &|it| it.slices = vec![false],
        "it doesn't say of each parameter whether it is a slice",
    );
    let (_, import) = healthy();
    let record = import.record();
    let longer = [
        &record[..8],
        &with_checksum([&record[8..record.len() - 8], &[0]].concat()),
    ]
    .concat();
    refuses(
        "record-long",
        &with_record(&longer),
        &["in `app::import`: ", "1 bytes are left over"],
    );
}

#[test]
fn a_call_that_is_not_as_its_record_says() {
    let differs = |name: &str, change: &dyn Fn(&mut Crossing), said: &str| {
        let (_, mut import) = healthy();
        change(&mut import);
        refuses(
            name,
            &with_record(&import.record()),
            &["in `app::import`: ", said],
        );
    };
    differs(
        "parameter",
        &|it| it.header.parameters[0] = ty::i16(),
        "a value of the type `u16` is given for a `i16`",
    );
    differs(
        "result",
        &|it| it.header.result = ty::i8(),
        "is given for a `i8`",
    );
    differs(
        "slice",
        &|it| it.slices = vec![false, false],
        "wrong about whether `core::slice::RefSlice` is a slice",
    );
    differs(
        "no-slice",
        &|it| it.slices = vec![true, true],
        "wrong about whether `u16` is a slice",
    );
    differs(
        "more",
        &|it| {
            it.header.parameters.push(ty::u8());
            it.slices.push(false);
        },
        "it calls C with 2 values, but its record has 3",
    );
    differs(
        "entry",
        &|it| (it.role, it.symbol) = (role::ENTRY, None),
        "it calls C, but its record says that C calls it",
    );
    differs(
        "pointer",
        &|it| it.role = role::CALL_OF_POINTER,
        "it calls its first argument, which isn't a pointer",
    );
    let (mut own, import) = healthy();
    own.forward(&import);
    call_all(&mut own, std::slice::from_ref(&import));
    refuses(
        "no-record",
        &own,
        &["in `app::import`: it calls C, but no record says how"],
    );
}

/// An author's static can have the id and the form of a record.
#[test]
fn a_constant_that_is_only_like_a_record() {
    let (mut own, mut import) = healthy();
    own.cross(&import);
    call_all(&mut own, std::slice::from_ref(&import));
    let expected = translated("no-forged", &own, &[]);
    import.symbol = Some("another".into());
    import.path = "nobody::has::this".into();
    own.record("nobody::has::this", &import.record());
    own.record("nobody::else", b"\x01\x02\x03");
    assert_eq!(translated("forged", &own, &[]), expected);
}

/// The name of a shim ends with a hash of its definition, so that the linker finds none that was made for other code.
#[test]
fn a_shim_of_a_rust_function() {
    let name = "rattle_shim_app_3a_3aprint_0123456789abcdef";
    let mut import = printing(name);
    import.role = role::SHIM_IMPORT;
    let text = translated("shim", &app_that_calls(&import), &[]);
    let [call] = &calls_in(&text, name)[..] else {
        panic!("{text}")
    };
    assert_eq!(call.arguments, ["ptr", "i32"]);
}

// ---- Pointers for C

/// The static that the compiler makes for a pointer of C's to the function with this path.
fn pointer_static(own: &mut Crate, name: &str, path: &str) -> u64 {
    let pair = own.structure(&format!("Pair{name}"), 2, &[], &[ty::term(0), ty::term(1)]);
    let terms = [
        term::of(ty::unit()),
        term::of(ty::non_null()),
        term::named(pair, &[0, 1]),
    ];
    let parts = [
        initial::scalar(ty::unit(), 0),
        initial::function(id(path), &[]),
    ];
    own.statics(
        name,
        &terms,
        ty::term(2),
        initial::aggregate(ty::term(2), 0, &parts),
        false,
    )
}

#[test]
fn a_pointer_is_to_the_code_that_c_calls() {
    let mut own = Crate::new("app");
    own.cross(&Crossing::import("getpid", &[], ty::i32()));
    let mut ours = Builder::new(&[ty::u8()], ty::u8());
    ours.set(ty::u8(), rvalue::operand(copy(0)));
    let ours = ours.give(copy(0));
    own.record(
        "app::ours",
        &Crossing::entry("app::ours", &ours, None).record(),
    );
    own.function("ours", ours.clone());
    own.function("plain", ours);
    let statics = [
        ("THEIRS", "getpid"),
        ("OURS", "app::ours"),
        ("PLAIN", "app::plain"),
    ]
    .map(|(name, path)| pointer_static(&mut own, name, path));
    // Another static may hold such a pointer.
    own.statics(
        "HOLDER",
        &[],
        ty::raw(),
        initial::pointer(id("app::OURS"), 0),
        true,
    );
    with_main(&mut own, |main| {
        for own in statics.into_iter().chain([id("app::HOLDER")]) {
            main.set(ty::raw(), rvalue::static_pointer(own));
        }
    });
    let text = translated("pointers", &own, &[]);
    assert!(text.contains("store ptr @getpid, ptr "), "{text}");
    let entry = text
        .lines()
        .find(|line| line.starts_with("define ") && line.contains("app::ours::entry\""))
        .unwrap();
    let entry = &entry[entry.find('@').unwrap()..entry.find("\"(").unwrap() + 1];
    assert!(text.contains(&format!("store ptr {entry}, ptr ")), "{text}");
    assert!(
        text.contains(&format!(
            "app::HOLDER\" = hidden global <{{ ptr }}> <{{ ptr {entry} }}>"
        )),
        "{text}"
    );
    // An ordinary pointer stays what it is, and the statics that stand for code aren't there.
    assert!(text.contains("app::PLAIN\" = hidden constant "));
    assert!(
        !text.contains("app::THEIRS\"") && !text.contains("app::OURS\""),
        "{text}"
    );
}

/// C may have a pointer to a function, wherever that is in a value.
#[test]
fn functions_that_c_is_given() {
    let pointer = |own: &mut Crate| {
        let own = own.function_pointer();
        term::named(own, &[])
    };
    let with = |name: &str, make: &dyn Fn(&mut Crate) -> Vec<Code>, is_slice: bool| {
        let mut own = Crate::new("app");
        let terms = make(&mut own);
        let last = terms.len() as u32 - 1;
        let mut import = Crossing::import("app::import", &[ty::term(last)], ty::unit());
        import.header.terms = terms;
        import.slices = vec![is_slice];
        own.cross(&import);
        call_all(&mut own, std::slice::from_ref(&import));
        let text = translated(&format!("callback-{name}"), &own, &[]);
        assert_eq!(
            text.matches("call void @\"app::import\"(").count(),
            1,
            "{text}"
        );
    };
    with("alone", &|own| vec![pointer(own)], false);
    let maybe = |own: &mut Crate| vec![pointer(own), term::uninit(ty::term(0))];
    with("maybe", &maybe, false);
    with(
        "inside",
        &|own| {
            let list = [
                pointer(own),
                term::named(own.id("List"), &[]),
                term::of(ty::u8()),
            ];
            own.structure(
                "List",
                0,
                &[list[0].clone(), node(6, &[&0u32, &1u32]), term::number(2)],
                &[ty::term(1)],
            );
            vec![structure(
                own,
                "Holder",
                &[term::of(ty::u8()), list[0].clone()],
            )]
        },
        false,
    );
    with(
        "slice",
        &|own| {
            let slice = own.slice_of_any("core::slice::MutSlice");
            vec![pointer(own), term::named(slice, &[0])]
        },
        true,
    );

    // C may give one too.
    let mut own = Crate::new("app");
    let mut import = Crossing::import("app::import", &[], ty::term(0));
    import.header.terms = vec![pointer(&mut own)];
    own.cross(&import);
    call_all(&mut own, std::slice::from_ref(&import));
    let text = translated("given", &own, &[]);
    assert!(
        text.contains("= call ptr @\"app::import\"() nobuiltin, !dbg !"),
        "{text}"
    );
}

#[test]
fn what_c_can_not_have() {
    // A vector has no type in the C that Rattle's declarations are for.
    let mut own = Crate::new("app");
    let vector = structure(&mut own, "Vector", &[term::simd(ty::f32(), 4)]);
    for (number, has_it) in ["app::Vector", "MaybeUninit<app::Vector>"]
        .into_iter()
        .enumerate()
    {
        let ty = || ty::term(number as u32);
        for (name, parameters, result) in [
            ("vector", vec![ty()], ty::unit()),
            ("vector-result", vec![], ty()),
        ] {
            let mut own = own.clone();
            let mut import = Crossing::import("app::import", &parameters, result);
            import.header.terms = vec![vector.clone(), term::uninit(ty::term(0))];
            own.cross(&import);
            call_all(&mut own, std::slice::from_ref(&import));
            let said = format!(
                "in `app::import`: passing the vector in `{has_it}` to or from C isn't supported"
            );
            refuses(&format!("{name}-{number}"), &own, &[&said]);
        }
    }

    let mut own = Crate::new("app");
    let mut generic = Builder::new(&[], ty::u8());
    generic.function.generics = 1;
    own.function("generic", generic.give(constant(ty::u8(), 1)));
    with_main(&mut own, |main| {
        main.set(
            ty::non_null(),
            rvalue::c_function_pointer(id("app::generic")),
        );
        main.set(
            ty::non_null(),
            rvalue::c_function_pointer(id("app::missing")),
        );
    });
    refuses(
        "generic-pointer",
        &own,
        &[
            "C can't have a pointer to `app::generic`, which is generic",
            "no body is given for `#",
        ],
    );
}

/// Values of all types go to a function and back through a pointer of C's, also those of types that C doesn't have.
#[test]
fn every_type_through_a_pointer_of_c() {
    let mut batch = Batch::new();
    let mut add = |name: String, term: Code, size: usize, is_bool: bool| {
        // What is in front of it and after it takes registers of both kinds.
        let mut same = Builder::new(
            &[ty::u8(), ty::term(0), ty::f32(), ty::term(0)],
            ty::term(0),
        );
        same.function.terms = vec![term.clone()];
        let same = batch
            .own
            .function(&format!("same {name}"), same.give(copy(3)));
        let mut record = Record::new();
        let own = record.it.ty(term);
        let given = record.operand(own.clone(), size);
        let pointer = record
            .it
            .set(ty::non_null(), rvalue::c_function_pointer(same));
        let other = record.it.variable(own.clone());
        let operands = [
            constant(ty::u8(), 1),
            copy(other),
            constant(ty::f32(), 0),
            given,
        ];
        let result = record.it.call(own.clone(), indirect_c(pointer), &operands);
        record.result(own, size, result);
        let fill = move |random: &mut Random, _: usize, own: &mut [u8]| {
            own.iter_mut().for_each(|byte| {
                *byte = random.word() as u8 & if is_bool { 1 } else { u8::MAX };
            });
        };
        let expect = |own: &[u8], results: &mut [u8]| results.copy_from_slice(own);
        batch.add(name, record, 0, Box::new(fill), Box::new(expect));
    };
    for lane in LANES {
        for shape in shapes(lane) {
            let term = match shape.count {
                None => term::of((lane.ty)()),
                Some(count) => term::simd((lane.ty)(), count),
            };
            add(shape.name(), term, shape.size(), lane.name == "boolean");
        }
        for count in [1, 2, 3, 4, 5, 9] {
            let size = lane.size() * count;
            let term = term::array((lane.ty)(), count as u64);
            add(
                format!("{count} {}", lane.name),
                term,
                size,
                lane.name == "boolean",
            );
        }
    }
    batch.check("crossing-pointers");
}

/// A pointer of C's is another kind than the program's own.
#[test]
fn a_pointer_of_c_as_one_of_the_program() {
    let mut own = Crate::new("app");
    with_main(&mut own, |main| {
        let pointer = main.set(ty::non_null(), rvalue::operand(constant(ty::non_null(), 8)));
        main.set(
            ty::non_null(),
            rvalue::function_pointer(indirect_c(pointer)),
        );
    });
    refuses(
        "mixed-pointers",
        &own,
        &["in `app::main`: a pointer of C's in place of one of the program's own has no meaning"],
    );
}
