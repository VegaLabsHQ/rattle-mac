//! What LLVM is told of values. What is expected here is from the official layouts, and `src/facts.rs` names their lines.

mod support;

use support::bodies::{Crate, Repr};
use support::build::Builder;
use support::encode::{
    Code, constant, copy, field, function, place, rvalue, statement, term, ty, unaligned,
};
use support::{modules, text_of};

/// A type, as the terms of a function that uses it, whose last one it is.
#[derive(Clone)]
struct Type(Vec<Code>);

impl Type {
    /// A function that takes these types and then this one, and gives something of another.
    fn builder(&self, parameters: &[Code], gives: bool) -> Builder {
        let mut it = Builder::new(parameters, if gives { self.ty() } else { ty::u32() });
        it.function.terms = self.0.clone();
        it
    }

    fn ty(&self) -> Code {
        ty::term(self.0.len() as u32 - 1)
    }
}

fn scalar(ty: Code) -> Type {
    Type(vec![term::of(ty)])
}

/// A type of the program, whose fields may be of the types that come before it.
fn declared(
    own: &mut Crate,
    name: &str,
    terms: &[Code],
    variants: &[Vec<Code>],
    repr: Repr,
) -> Type {
    Type(vec![term::named(
        own.ty(name, 0, terms, variants, repr),
        &[],
    )])
}

/// A program with a type in it, and the text of what `make` gives for that.
struct Program {
    own: Crate,
    main: Builder,
}

impl Program {
    fn new() -> Self {
        Program {
            own: Crate::new("app"),
            main: Builder::new(&[], ty::u8()),
        }
    }

    /// Adds a function that something calls, with arguments that are read from anywhere. Nothing runs this.
    fn add(&mut self, name: &str, it: Builder) {
        let (terms, parameters) = (it.function.terms.clone(), it.function.parameters.clone());
        let result = it.function.result.clone();
        let callee = self.own.function(name, it.function);
        let caller = Builder::new(&[], ty::unit());
        let mut caller = Builder {
            function: support::bodies::Function {
                terms,
                ..caller.function
            },
        };
        let mut arguments = Vec::new();
        for parameter in parameters {
            let from = place(constant(ty::raw(), 64), parameter.clone(), &[]);
            arguments.push(caller.set(parameter, rvalue::load(from)));
        }
        caller.call(result, function(callee, &[]), &arguments);
        let caller = caller.give(support::encode::unit());
        let caller = self.own.function(&format!("{name}-caller"), caller);
        self.main.call(ty::unit(), function(caller, &[]), &[]);
    }

    /// The text of the whole program, without where its instructions are from.
    fn text(mut self, name: &str) -> String {
        self.own.function("main", self.main.done());
        let text = text_of(&modules(name, "app", &[self.own.file()]));
        let line = |line: &str| line.split(", !dbg ").next().unwrap().to_string() + "\n";
        text.lines().map(line).collect()
    }
}

/// The text of a function.
fn text_in<'a>(text: &'a str, name: &str) -> &'a str {
    let named = format!("app::{name}\"");
    let mut parts = text.split("\ndefine ").skip(1);
    let is_own = |part: &&str| part.lines().next().unwrap().contains(&named);
    let found = parts
        .find(is_own)
        .unwrap_or_else(|| panic!("no function is `{name}`"));
    found.split("\n}").next().unwrap()
}

/// The types that the tests are about, by names, with how each is passed and returned.
fn types(own: &mut Crate) -> Vec<(&'static str, Type, &'static str, &'static str)> {
    let mut all = vec![
        ("u32", scalar(ty::u32()), "i32 noundef", "noundef i32"),
        ("u128", scalar(ty::u128()), "i128 noundef", "noundef i128"),
        ("f32", scalar(ty::f32()), "float noundef", "noundef float"),
        (
            "maybe_f64",
            scalar(ty::maybe_f64()),
            "double noundef",
            "noundef double",
        ),
        ("raw", scalar(ty::raw()), "ptr noundef", "noundef ptr"),
        (
            "non_null",
            scalar(ty::non_null()),
            "ptr noundef nonnull",
            "noundef nonnull ptr",
        ),
        (
            "bool",
            scalar(ty::boolean()),
            "i8 noundef range(i8 0, 2)",
            "noundef range(i8 0, 2) i8",
        ),
        (
            "lanes",
            Type(vec![term::simd(ty::f32(), 4)]),
            "<4 x float> noundef",
            "noundef <4 x float>",
        ),
        (
            "bools",
            Type(vec![term::simd(ty::boolean(), 16)]),
            "<16 x i8> noundef",
            "noundef <16 x i8>",
        ),
        // What may be uninitialized
        ("uninit", Type(vec![term::uninit(ty::u64())]), "i64", "i64"),
        (
            "uninit_address",
            Type(vec![term::uninit(ty::non_null())]),
            "ptr",
            "ptr",
        ),
        (
            "uninit_bytes",
            Type(vec![term::uninit(ty::u8()), term::array(ty::term(0), 3)]),
            "i8, i8, i8",
            "{ i8, i8, i8 }",
        ),
        (
            "bytes_in_uninit",
            Type(vec![term::array(ty::u8(), 2), term::uninit(ty::term(0))]),
            "i8, i8",
            "{ i8, i8 }",
        ),
        // Too many parts to be passed one by one, so what lies between them goes along.
        (
            "bytes",
            Type(vec![term::array(ty::u8(), 9)]),
            "[2 x i64]",
            "[2 x i64]",
        ),
    ];
    let never = own.ty("Never", 0, &[], &[], Repr::default());
    let mut add = |name, terms: &[Code], variants: &[Vec<Code>], repr, passed, returned| {
        all.push((
            name,
            declared(own, name, terms, variants, repr),
            passed,
            returned,
        ));
    };
    let plain = Repr::default;
    let valid = |first, last| Repr {
        valid: Some((first, last)),
        ..Repr::default()
    };
    add(
        "Slice",
        &[],
        &[vec![ty::non_null(), ty::u64()]],
        plain(),
        "ptr noundef nonnull, i64 noundef",
        "noundef { ptr, i64 }",
    );
    // Three bytes lie between these two, but they aren't in a part of either.
    add(
        "Padded",
        &[],
        &[vec![ty::u8(), ty::u32()]],
        plain(),
        "i8 noundef, i32 noundef",
        "noundef { i8, i32 }",
    );
    add(
        "HalfKnown",
        &[term::uninit(ty::u32())],
        &[vec![ty::u32(), ty::term(0)]],
        plain(),
        "i32 noundef, i32",
        "{ i32, i32 }",
    );
    add(
        "NonZero",
        &[],
        &[vec![ty::u32()]],
        valid(1, u64::from(u32::MAX)),
        "i32 noundef range(i32 1, 0)",
        "noundef range(i32 1, 0) i32",
    );
    add(
        "Digit",
        &[],
        &[vec![ty::u8()]],
        valid(0, 9),
        "i8 noundef range(i8 0, 10)",
        "noundef range(i8 0, 10) i8",
    );
    add(
        "Whole",
        &[],
        &[vec![ty::u64()]],
        valid(0, u64::MAX),
        "i64 noundef",
        "noundef i64",
    );
    add(
        "Cell",
        &[],
        &[vec![ty::boolean()]],
        Repr {
            hides_niche: true,
            ..plain()
        },
        "i8 noundef range(i8 0, 2)",
        "noundef range(i8 0, 2) i8",
    );
    add(
        "Color",
        &[],
        &[vec![], vec![], vec![]],
        plain(),
        "i8 noundef range(i8 0, 3)",
        "noundef range(i8 0, 3) i8",
    );
    let signs = Repr {
        discriminants: vec![-1, 0, 1],
        ..plain()
    };
    add(
        "Sign",
        &[],
        &[vec![], vec![], vec![]],
        signs,
        "i8 noundef",
        "noundef i8",
    );
    let far = Repr {
        discriminants: vec![254, 255],
        tag: Some(0),
        ..plain()
    };
    add(
        "Last",
        &[],
        &[vec![], vec![]],
        far,
        "i8 noundef range(i8 254, 0)",
        "noundef range(i8 254, 0) i8",
    );
    // The number is only there in the second variant.
    add(
        "OptionU32",
        &[],
        &[vec![], vec![ty::u32()]],
        plain(),
        "i32 noundef range(i32 0, 2), i32",
        "{ i32, i32 }",
    );
    add(
        "OptionAddress",
        &[],
        &[vec![], vec![ty::non_null()]],
        plain(),
        "ptr noundef",
        "noundef ptr",
    );
    add(
        "OptionBool",
        &[],
        &[vec![], vec![ty::boolean()]],
        plain(),
        "i8 noundef range(i8 0, 3)",
        "noundef range(i8 0, 3) i8",
    );
    add(
        "OptionSlice",
        &[],
        &[vec![], vec![ty::non_null(), ty::u64()]],
        plain(),
        "ptr noundef, i64",
        "{ ptr, i64 }",
    );
    // Both variants have a number there, so it is always initialized.
    add(
        "Either",
        &[],
        &[vec![ty::u32()], vec![ty::f32()]],
        plain(),
        "i32 noundef range(i32 0, 2), i32 noundef",
        "noundef { i32, i32 }",
    );
    add(
        "EitherBool",
        &[],
        &[vec![ty::boolean()], vec![ty::u8()]],
        plain(),
        "i8 noundef range(i8 0, 2), i8 noundef",
        "noundef { i8, i8 }",
    );
    // The range ends with the numbers of its field.
    add(
        "EndsFar",
        &[],
        &[vec![ty::u8()]],
        valid(5, 1000),
        "i8 noundef range(i8 5, 0)",
        "noundef range(i8 5, 0) i8",
    );
    // No value is of the first variant.
    add(
        "OnlySecond",
        &[term::named(never, &[])],
        &[vec![ty::u64(), ty::term(0)], vec![ty::non_null()]],
        plain(),
        "i64 noundef range(i64 1, 2), i64 noundef",
        "noundef { i64, i64 }",
    );
    // Each element of an array has the facts of its own parts.
    let option = [vec![], vec![ty::u32()]];
    let option = own.ty("Element", 0, &[], &option, Repr::default());
    all.push((
        "options",
        Type(vec![term::named(option, &[]), term::array(ty::term(0), 2)]),
        "i32 noundef range(i32 0, 2), i32, i32 noundef range(i32 0, 2), i32",
        "{ i32, i32, i32, i32 }",
    ));
    all.push((
        "two_bools",
        Type(vec![term::array(ty::boolean(), 2)]),
        "i8 noundef range(i8 0, 2), i8 noundef range(i8 0, 2)",
        "noundef { i8, i8 }",
    ));
    all
}

#[test]
fn what_is_passed_and_returned() {
    let mut program = Program::new();
    let all = types(&mut program.own);
    for (name, own, ..) in &all {
        let mut it = own.builder(&[own.ty()], true);
        it.add(statement::give(copy(0)));
        program.add(&format!("pass_{name}"), it);
    }
    let text = program.text("facts-passed");
    for (name, _, passed, returned) in all {
        let line = text_in(&text, &format!("pass_{name}"))
            .lines()
            .next()
            .unwrap();
        let (before, after) = line.split_once(" @\"").unwrap();
        assert_eq!(before, format!("hidden {returned}"), "{name}");
        let parameters = after.split_once('(').unwrap().1;
        let parameters = parameters.split_once(") nounwind").unwrap().0;
        let without_names: Vec<&str> = parameters
            .split(", ")
            .map(|it| it.split(" %a").next().unwrap())
            .collect();
        assert_eq!(without_names.join(", "), passed, "{name}");
        // Whoever only has the declaration is told the same.
        let calls: Vec<&str> = text
            .lines()
            .filter(|line| line.contains(" call ") && line.contains(&format!("app::pass_{name}\"")))
            .collect();
        assert_eq!(calls.len(), 1, "{name}");
        // The caller doesn't return the value, so the call can't take the caller's place.
        assert!(
            calls[0].contains(&format!("= notail call {} @", returned)),
            "{name}: {}",
            calls[0]
        );
    }
}

#[test]
fn what_is_loaded() {
    let known = [
        ("u32", ty::u32(), "load i32, ptr %t1, align 4, !noundef !{}"),
        (
            "f64",
            ty::f64(),
            "load double, ptr %t1, align 8, !noundef !{}",
        ),
        ("raw", ty::raw(), "load ptr, ptr %t1, align 8, !noundef !{}"),
        (
            "non_null",
            ty::non_null(),
            "load ptr, ptr %t1, align 8, !nonnull !{}, !noundef !{}",
        ),
        (
            "bool",
            ty::boolean(),
            "load i8, ptr %t1, align 1, !range !{i8 0, i8 2}, !noundef !{}",
        ),
    ];
    let mut program = Program::new();
    for (name, own, _) in &known {
        for (how, projections) in [("aligned", vec![]), ("unaligned", vec![unaligned()])] {
            let mut it = scalar(own.clone()).builder(&[ty::raw()], true);
            let value = it.set(
                own.clone(),
                rvalue::load(place(copy(0), own.clone(), &projections)),
            );
            it.function.result = own.clone();
            it.add(statement::give(value));
            program.add(&format!("{how}_{name}"), it);
        }
    }
    let text = program.text("facts-loaded");
    for (name, _, expected) in known {
        let own = text_in(&text, &format!("aligned_{name}"));
        assert!(own.contains(expected), "{name}: {own}");
        let own = text_in(&text, &format!("unaligned_{name}"));
        let (start, end) = expected.split_once("align ").unwrap();
        let expected = format!("{start}align 1{}", &end[1..]);
        assert!(own.contains(&expected), "{name}: {own}");
    }
}

/// Reads types that may have uninitialized bytes, in every way that a value is read.
#[test]
fn nothing_is_said_of_what_may_be_uninitialized() {
    let mut program = Program::new();
    let all = types(&mut program.own);
    let is_unknown = |name: &str| {
        [
            "uninit",
            "uninit_address",
            "uninit_bytes",
            "bytes_in_uninit",
        ]
        .contains(&name)
    };
    let unknown: Vec<_> = all.into_iter().filter(|it| is_unknown(it.0)).collect();
    assert_eq!(unknown.len(), 4);
    for (name, own, ..) in &unknown {
        // From memory to a local, to an argument, to a result and back.
        let mut it = own.builder(&[ty::raw(), own.ty()], true);
        let loaded = it.set(own.ty(), rvalue::load(place(copy(0), own.ty(), &[])));
        it.add(statement::store(place(copy(0), own.ty(), &[]), copy(1)));
        it.add(statement::give(loaded));
        program.add(&format!("read_{name}"), it);
    }
    // The part of an enum that only one variant has, and what lies between the fields of a struct.
    let option = declared(
        &mut program.own,
        "Maybe",
        &[],
        &[vec![], vec![ty::u32()]],
        Repr::default(),
    );
    let mut it = option.builder(&[ty::raw()], true);
    let loaded = it.set(option.ty(), rvalue::load(place(copy(0), option.ty(), &[])));
    it.add(statement::give(loaded));
    program.add("read_option", it);
    let text = program.text("facts-uninitialized");
    for (name, ..) in unknown {
        let own = text_in(&text, &format!("read_{name}"));
        // The address that it reads from is all that is known.
        let body = own.split_once('\n').unwrap().1;
        for fact in ["noundef", "nonnull", "range", "assume"] {
            assert!(!body.contains(fact), "`{fact}` in {name}: {own}");
        }
    }
    let own = text_in(&text, "read_option");
    let returned = own.split("return:").nth(1).unwrap();
    assert!(!returned.contains("noundef"), "{own}");
}

/// The one line of a function that has this text.
fn line_with<'a>(own: &'a str, part: &str) -> &'a str {
    let lines: Vec<&str> = own.lines().filter(|line| line.contains(part)).collect();
    assert_eq!(lines.len(), 1, "`{part}` in {own}");
    lines[0].trim()
}

#[test]
fn what_a_tag_can_be() {
    let mut program = Program::new();
    let own = &mut program.own;
    let wide = Repr {
        discriminants: vec![3, 7, 5],
        tag: Some(2),
        ..Repr::default()
    };
    let cases = [
        (
            "Three",
            vec![vec![], vec![], vec![]],
            Repr::default(),
            "load i8, ptr %t1, align 1, !range !{i8 0, i8 3}, !noundef !{}",
        ),
        (
            "Wide",
            vec![vec![], vec![], vec![]],
            wide,
            "load i32, ptr %t1, align 4, !range !{i32 3, i32 8}, !noundef !{}",
        ),
        // Every other number stands for the second variant.
        (
            "Niche",
            vec![vec![], vec![ty::non_null()]],
            Repr::default(),
            "load i64, ptr %t1, align 8, !noundef !{}",
        ),
    ];
    let mut all = Vec::new();
    for (name, variants, repr, expected) in cases {
        let own = declared(own, name, &[], &variants, repr);
        all.push((name, own, expected));
    }
    for (name, own, _) in &all {
        let mut it = own.builder(&[ty::raw()], false);
        let found = it.set(ty::u32(), rvalue::variant_at(place(copy(0), own.ty(), &[])));
        it.add(statement::give(found));
        program.add(&format!("at_{name}"), it);
    }
    let text = program.text("facts-tags");
    for (name, _, expected) in all {
        let own = text_in(&text, &format!("at_{name}"));
        assert!(own.contains(expected), "{name}: {own}");
    }
}

/// Whoever looks at an `Option` next finds that it has something, without a test.
#[test]
fn a_variant_without_a_tag_is_told_apart_where_it_is_made() {
    let mut program = Program::new();
    let own = &mut program.own;
    let address = declared(
        own,
        "Address",
        &[],
        &[vec![], vec![ty::non_null()]],
        Repr::default(),
    );
    let digit = Repr {
        valid: Some((0, 9)),
        ..Repr::default()
    };
    let digit = own.ty("Digit", 0, &[], &[vec![ty::u8()]], digit);
    let terms = [term::named(digit, &[])];
    let several = declared(
        own,
        "Several",
        &terms,
        &[vec![], vec![], vec![ty::term(0)]],
        Repr::default(),
    );
    let number = declared(
        own,
        "Number",
        &[],
        &[vec![], vec![ty::u32()]],
        Repr::default(),
    );
    let digit = Type(vec![term::named(digit, &[])]);
    let boolean = declared(
        own,
        "Bool",
        &[],
        &[vec![], vec![ty::boolean()]],
        Repr::default(),
    );
    let cases = [
        (
            "some_address",
            &address,
            scalar(ty::non_null()),
            1,
            Some("icmp ne ptr %t4, null"),
        ),
        ("no_address", &address, scalar(ty::unit()), 0, None),
        // 10 and 11 stand for the first two.
        ("some_digit", &several, digit, 2, Some("icmp ugt i8 %t5, 1")),
        ("no_digit", &several, scalar(ty::unit()), 1, None),
        (
            "some_bool",
            &boolean,
            scalar(ty::boolean()),
            1,
            Some("icmp ne i8 %t4, 2"),
        ),
        // The tag is beside the number.
        ("some_number", &number, scalar(ty::u32()), 1, None),
    ];
    for (name, own, payload, variant, _) in &cases {
        let mut terms = payload.0.clone();
        terms.extend(own.0.clone());
        let payload = payload.ty();
        let made = ty::term(terms.len() as u32 - 1);
        let mut it = Builder::new(std::slice::from_ref(&payload), made.clone());
        it.function.terms = terms;
        let has_payload = name.starts_with("some");
        let fields = if has_payload { vec![copy(0)] } else { vec![] };
        let value = it.set(made.clone(), rvalue::construct(made, *variant, &fields));
        it.add(statement::give(value));
        program.add(name, it);
    }
    let text = program.text("facts-made");
    for (name, .., expected) in cases {
        let own = text_in(&text, name);
        let Some(expected) = expected else {
            assert!(!own.contains("assume"), "{name}: {own}");
            continue;
        };
        let assumed = line_with(own, "call void @llvm.assume(i1 ");
        let test = assumed.split("(i1 ").nth(1).unwrap().trim_end_matches(')');
        let test = line_with(own, &format!("{test} = "));
        let without_numbers = |text: &str| {
            text.split_whitespace()
                .filter(|it| !it.starts_with("%t"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            without_numbers(test.split_once("= ").unwrap().1),
            without_numbers(expected),
            "{name}: {own}"
        );
    }
    // What is compared with 1 there is how far it is from the first of the two.
    line_with(text_in(&text, "some_digit"), " = sub i8 ");
    assert!(text_in(&text, "some_digit").contains(", 10\n"));
}

/// The parameters of this function are too large to be passed in registers, so its caller has them in memory.
#[test]
fn what_is_read_from_a_parameter_in_memory() {
    let mut program = Program::new();
    let fields = vec![
        ty::boolean(),
        ty::non_null(),
        ty::u64(),
        ty::u64(),
        ty::u64(),
    ];
    let large = declared(&mut program.own, "Large", &[], &[fields], Repr::default());
    for (name, is_changed) in [("borrowed", false), ("changed", true)] {
        for (index, field) in [(0, ty::boolean()), (1, ty::non_null())] {
            let mut it = large.builder(&[large.ty()], true);
            it.function.result = field.clone();
            if is_changed {
                it.add(statement::assign(0, rvalue::operand(copy(0))));
            }
            let found = it.set(field, rvalue::extract(copy(0), 0, index));
            it.add(statement::give(found));
            program.add(&format!("{name}_{index}"), it);
        }
    }
    let text = program.text("facts-parameters");
    for (name, expected) in [
        ("borrowed_0", ", !range !{i8 0, i8 2}, !noundef !{}"),
        ("borrowed_1", ", !nonnull !{}, !noundef !{}"),
    ] {
        let own = text_in(&text, name);
        assert_eq!(own.matches(expected).count(), 1, "{name}: {own}");
    }
    // LLVM has those in registers, where such a fact would only become an assumption.
    for name in ["changed_0", "changed_1"] {
        let own = text_in(&text, name).split_once('\n').unwrap().1;
        assert!(!own.contains("noundef"), "{name}: {own}");
    }
}

/// The place of a field says nothing of what the field is in, whose range may not hold there.
#[test]
fn a_field_that_is_read_without_its_struct() {
    let mut program = Program::new();
    let repr = Repr {
        valid: Some((1, u64::from(u16::MAX))),
        ..Repr::default()
    };
    let own = declared(&mut program.own, "NonZero", &[], &[vec![ty::u16()]], repr);
    let mut it = own.builder(&[ty::raw()], true);
    it.function.result = ty::u16();
    let place = place(copy(0), own.ty(), &[field(0, 0)]);
    let found = it.set(ty::u16(), rvalue::load(place));
    it.add(statement::give(found));
    program.add("through_place", it);
    let text = program.text("facts-valid");
    let own = text_in(&text, "through_place");
    assert!(
        own.contains("load i16, ptr %t1, align 2, !noundef !{}"),
        "{own}"
    );
    assert!(!own.contains("range"), "{own}");
}

/// LLVM would choose between two results of several parts as a whole, and lose what it knows of each part.
#[test]
fn a_result_of_several_parts_is_returned_once() {
    let mut program = Program::new();
    let pair = declared(
        &mut program.own,
        "Pair",
        &[],
        &[vec![ty::u64(), ty::u64()]],
        Repr::default(),
    );
    let bytes = Type(vec![term::array(ty::u8(), 9)]);
    for (name, own) in [
        ("pair", pair),
        ("bytes", bytes),
        ("number", scalar(ty::u64())),
    ] {
        let mut it = own.builder(&[ty::boolean(), own.ty(), own.ty()], true);
        let give = |local| [statement::give(copy(local))];
        it.add(statement::cond(copy(0), &give(1), &give(2)));
        program.add(&format!("choose_{name}"), it);
    }
    let text = program.text("facts-returned");
    for (name, count) in [("pair", 1), ("bytes", 1), ("number", 2)] {
        let own = text_in(&text, &format!("choose_{name}"));
        assert_eq!(own.matches("\n  ret ").count(), count, "{name}: {own}");
    }
}

/// A development build inlines nothing across modules.
#[test]
fn a_closure_is_in_each_module_that_uses_it() {
    let mut own = Crate::new("app");
    let mut main = Builder::new(&[], ty::u8());
    let hints = [[false, false, false], [false, true, false]];
    for (number, name, hints) in [
        (0, "main::closure-1::FnMut::call_mut", hints[0]),
        (1, "main::closure-2::FnMut::call_mut", hints[1]),
        (2, "main::enclosure::call", hints[0]),
    ] {
        let mut it = Builder::new(&[], ty::u8());
        it.function.hints = hints;
        let it = own.function(name, it.give(constant(ty::u8(), number)));
        main.call(ty::u8(), function(it, &[]), &[]);
    }
    own.function("main", main.done());
    let text = text_of(&modules("facts-closures", "app", &[own.file()]));
    for (name, is_copied) in [
        ("closure-1", true),
        ("closure-2", false),
        ("enclosure", false),
    ] {
        let is_own = |line: &&str| line.starts_with("define ") && line.contains(name);
        let line = text.lines().find(is_own).unwrap();
        assert_eq!(
            line.starts_with("define linkonce_odr hidden "),
            is_copied,
            "{line}"
        );
    }
}
