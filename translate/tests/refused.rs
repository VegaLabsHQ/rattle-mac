//! What can't be translated refuses the whole program: it names what is wrong, ends with 1 and writes nothing.

mod support;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use support::bodies::{Crate, Function, Impl, Repr, with_checksum};
use support::build::Builder;
use support::encode::{
    ANY_NAN, BINARY64, Code, SEQ_CST, STRICT, binary, constant, copy, function, id, impl_constant,
    initial, intrinsic, known, mask, method, nested, rvalue, statement, table_part, term, ty,
    unary, vector,
};
use support::{files_in, translate};

/// Translates files whose program starts in the crate `app`, and expects an error with all of this in it.
fn refuses(name: &str, files: &[Vec<u8>], expected: &[&str]) {
    let (output, folder) = translate(&format!("refused-{name}"), "app", files);
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{name}: {said}");
    assert!(output.stdout.is_empty(), "{name}: it wrote to its output");
    for part in expected {
        assert!(said.contains(part), "{name}: `{part}` isn't in:\n{said}");
    }
    assert_eq!(
        files_in(&folder),
        Vec::<std::path::PathBuf>::new(),
        "{name}: it wrote files"
    );
}

/// The crate `app`, whose `main` calls a function `app::bad` with this body.
fn app(bad: Builder) -> Crate {
    app_with(Crate::new("app"), bad)
}

fn app_with(mut app: Crate, bad: Builder) -> Crate {
    let bad = app.function("bad", bad.done());
    let mut main = Builder::new(&[], ty::u8());
    let result = main.call(ty::u8(), function(bad, &[]), &[]);
    app.function("main", main.give(result));
    app
}

fn empty() -> Builder {
    Builder::new(&[], ty::u8())
}

const MARK: u64 = 0x1122_3344_5566_7788;

fn healthy() -> Crate {
    let mut good = empty();
    good.set(ty::u64(), rvalue::operand(constant(ty::u64(), MARK)));
    app(good)
}

/// Changes one bit of the byte that comes this much after a mark.
fn changed_at(file: &[u8], mark: &[u8], after: usize) -> Vec<u8> {
    let at = file
        .windows(mark.len())
        .position(|part| part == mark)
        .unwrap()
        + after;
    let mut file = file.to_vec();
    file[at] ^= 0x10;
    file
}

#[test]
fn a_healthy_program_is_translated() {
    let (output, folder) = translate("refused-nothing", "app", &[healthy().file()]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!files_in(&folder).is_empty());
}

#[test]
fn a_changed_constant() {
    let file = changed_at(&healthy().file(), &MARK.to_le_bytes(), 3);
    refuses(
        "changed-constant",
        &[file],
        &["0.bodies", "the items of the file changed"],
    );
}

#[test]
fn each_part_of_a_changed_file() {
    let file = healthy().file_with_directory(b"some pages", b"a directory");
    let (output, _) = translate("refused-no-directory", "app", std::slice::from_ref(&file));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let depth = 128u32.to_le_bytes();
    refuses(
        "versions",
        // The crate's name is there first of all.
        &[changed_at(&file, b"\x03app", 2)],
        &["the versions of the file changed"],
    );
    refuses(
        "depth",
        &[changed_at(&file, &depth, 0)],
        &["the limit on types of the file changed"],
    );
    refuses(
        "directory",
        &[changed_at(&file, b"a directory", 2)],
        &["the directory of the file changed"],
    );
    let mut footer = file.clone();
    let end = footer.len();
    footer[end - 12] ^= 1;
    refuses(
        "footer",
        &[footer],
        &["the directory's length of the file changed"],
    );
    for length in [0, 10, 40, end / 2, end - 1] {
        refuses("shortened", &[file[..length].to_vec()], &["0.bodies"]);
    }
}

/// What is beside the bodies may say nothing, but not something wrong.
#[test]
fn each_part_of_a_changed_file_beside_the_bodies() {
    let own = healthy();
    let pointees = Function {
        parameters: vec![ty::u64()],
        result: ty::unit(),
        ..Function::default()
    };
    let with = |passing: u8| own.references(false, &[(MARK, vec![passing], pointees.clone())]);
    let file = with(1);
    let (output, _) = translate("refused-no-references", "app", &[own.file(), file.clone()]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let refuses = |name: &str, file: Vec<u8>, expected: &[&str]| {
        let expected = [&["1.bodies"], expected].concat();
        refuses(
            &format!("references-{name}"),
            &[own.file(), file],
            &expected,
        );
    };
    let line = file.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    for (name, at, part) in [
        ("bodies", line, "the first part"),
        ("unsafe", line + 8, "the first part"),
        ("function", line + 8 + 1 + 8 + 1, "the list of functions"),
    ] {
        let mut file = file.clone();
        file[at] ^= 1;
        refuses(name, file, &[part, "changed"]);
    }
    for length in [line, line + 5, file.len() / 2, file.len() - 1] {
        refuses("shortened", file[..length].to_vec(), &[]);
    }
    refuses("passing", with(5), &["no parameter is passed in the way 5"]);
}

/// The files that are beside the bodies may come anywhere among them, and are never named in place of one.
#[test]
fn files_beside_the_bodies_in_any_order() {
    let own = healthy();
    let beside = own.references(false, &[]);
    let mut other = Crate::new("other");
    other.compiler = "fedcba9876543210".into();
    refuses(
        "references-first",
        &[beside, own.file(), other.file()],
        &["1.bodies", "2.bodies", "different compilers"],
    );
}

#[test]
fn a_file_of_another_kind() {
    let mut object = healthy();
    object.kind = "object".into();
    refuses(
        "kind",
        &[object.file()],
        &["0.bodies", "`object`", "`bodies`"],
    );
    refuses("no-kind", &[b"\x7fELF".to_vec()], &["0.bodies", "`rattle`"]);
    refuses(
        "program",
        &[b"VRTMIR01\0\0\0\0\0\0\0\0".to_vec()],
        &[
            "0.bodies",
            "a whole program",
            "`translate programs` takes it",
        ],
    );
}

#[test]
fn files_from_two_compilers() {
    let mut other = Crate::new("other");
    other.compiler = "fedcba9876543210".into();
    refuses(
        "compilers",
        &[healthy().file(), other.file()],
        &["0.bodies", "1.bodies", "different compilers"],
    );
    let mut deeper = Crate::new("other");
    deeper.max_type_depth = 129;
    refuses(
        "depths",
        &[healthy().file(), deeper.file()],
        &["0.bodies", "1.bodies", "depths"],
    );
}

/// The official semantics gives none of these a meaning, and the official type checker refuses each.
#[test]
fn operators_on_types_that_they_do_not_take() {
    let with = |name: &str, result: Code, value: Code, expected: &str| {
        let mut bad = empty();
        bad.set(result, value);
        let expected = ["in `app::bad`", expected, "has no meaning"];
        refuses(&format!("meaning-{name}"), &[app(bad).file()], &expected);
    };
    let two = |op: Code, ty: fn() -> Code| {
        let one = constant(ty(), 1);
        rvalue::binary(op, ty(), one.clone(), one)
    };
    with(
        "order-of-bools",
        ty::i8(),
        two(binary::three_way(), ty::boolean),
        "ThreeWay on Bool",
    );
    with(
        "deposit-of-bools",
        ty::boolean(),
        two(binary::bit_deposit(), ty::boolean),
        "BitDeposit on Bool",
    );
    with(
        "and-of-floats",
        ty::f32(),
        two(binary::and(), ty::f32),
        "BitAnd on a float",
    );
    with(
        "sum-of-pointers",
        ty::raw(),
        two(binary::add(STRICT), ty::raw),
        "Add(Strict) on RawPointer",
    );
    let of_one = |op: Code, ty: fn() -> Code| rvalue::unary(op, ty(), constant(ty(), 1));
    with(
        "root-of-integer",
        ty::u32(),
        of_one(unary::sqrt(STRICT), ty::u32),
        "Sqrt(Strict) on an integer",
    );
    with(
        "not-of-float",
        ty::f64(),
        of_one(unary::not(), ty::f64),
        "Not on a float",
    );
    let one = || constant(ty::u64(), 1);
    with(
        "cast-to-pointer",
        ty::raw(),
        rvalue::cast(ty::u64(), ty::raw(), one()),
        "Cast from Int(U64) to RawPointer",
    );
    with(
        "bits-of-pointer",
        ty::raw(),
        rvalue::bit_cast(ty::u64(), ty::raw(), one()),
        "BitCast from Int(U64) to RawPointer",
    );
    with(
        "bits-from-pointer",
        ty::u64(),
        rvalue::bit_cast(ty::raw(), ty::u64(), constant(ty::raw(), 1)),
        "BitCast from RawPointer to Int(U64)",
    );
    with(
        "bits-of-other-size",
        ty::f32(),
        rvalue::bit_cast(ty::u64(), ty::f32(), one()),
        "BitCast from Int(U64) to Float(Binary32)",
    );
    with(
        "offset-from-number",
        ty::raw(),
        rvalue::intrinsic(intrinsic::offset(), &[one(), one()]),
        "Offset of (i64, i64) has no meaning",
    );
    with(
        "funnel-of-two-types",
        ty::u64(),
        rvalue::intrinsic(
            intrinsic::funnel_shl(),
            &[one(), constant(ty::u32(), 1), one()],
        ),
        "FunnelShl of (i64, i32, i64) has no meaning",
    );
    let shifted = intrinsic::fetch(binary::shl(STRICT), SEQ_CST, ty::u64());
    with(
        "atomic-shift",
        ty::u64(),
        rvalue::intrinsic(shifted, &[constant(ty::raw(), 8), one()]),
        "an atomic Shl(Strict)",
    );
}

/// The same for vectors.
#[test]
fn operations_on_lanes_that_they_do_not_take() {
    // Each gets vectors with these lanes and counts, and gives one with the last.
    type Lanes = (fn() -> Code, u32);
    let with = |name: &str, all: &[Lanes], operation: &dyn Fn(&[Code]) -> Code, expected: &str| {
        let mut bad = empty();
        let types: Vec<Code> = all
            .iter()
            .map(|(lane, count)| bad.ty(term::simd(lane(), *count)))
            .collect();
        let operands: Vec<Code> = types
            .iter()
            .map(|own| copy(bad.variable(own.clone())))
            .collect();
        bad.set_vector(types.last().unwrap().clone(), operation(&operands));
        let name = format!("lanes-{name}");
        refuses(&name, &[app(bad).file()], &["in `app::bad`", expected]);
    };
    let bytes: Lanes = (ty::u8, 8);
    let floats: Lanes = (ty::f32, 8);
    with(
        "size",
        &[bytes],
        &|_| vector::each_lane(rvalue::size_of(ty::u8())),
        "SizeOf in each lane has no meaning",
    );
    with(
        "distance",
        &[(ty::raw, 2), (ty::i64, 2)],
        &|it| {
            let both = [it[0].clone(), it[0].clone()];
            vector::each_lane(rvalue::intrinsic(intrinsic::distance(), &both))
        },
        "Distance of (<2 x ptr>, <2 x ptr>) in each lane has no meaning",
    );
    with(
        "numbers",
        &[floats],
        &|_| vector::lane_indices(),
        "a lane's number as Float(Binary32) has no meaning",
    );
    with(
        "mask",
        &[floats],
        &|it| {
            vector::masked_load(
                mask::first_lanes(constant(ty::f32(), 0)),
                constant(ty::raw(), 0),
                it[0].clone(),
            )
        },
        "a mask of the first Float(Binary32) has no meaning",
    );
    with(
        "table",
        &[floats, bytes, floats],
        &|it| vector::swizzle(it[0].clone(), it[1].clone()),
        "a table of Float(Binary32) by Int(U8) has no meaning",
    );
    for (name, block) in [("no-block", 0), ("block", 3), ("large-block", 16)] {
        with(
            name,
            &[bytes],
            &|it| vector::swizzle_in(Some(block), it[0].clone(), it[0].clone()),
            &format!("a table of 8 in blocks of {block} for 8 lanes has no meaning"),
        );
    }
    with(
        "other-table",
        &[(ty::u8, 4), bytes],
        &|it| vector::swizzle_in(Some(4), it[0].clone(), it[1].clone()),
        "a table of 4 in blocks of 4 for 8 lanes has no meaning",
    );
    with(
        "wrong-table",
        &[(ty::i8, 8), bytes],
        &|it| vector::swizzle(it[0].clone(), it[1].clone()),
        "`i8` is given for a `u8`",
    );
    for (name, last) in [("shuffle", 12), ("shuffle-far", u32::MAX)] {
        with(
            name,
            &[(ty::u8, 4), bytes],
            &|it| vector::shuffle(it[0].clone(), it[1].clone(), &[0, 1, 2, 3, 4, 5, 6, last]),
            &format!("the lane {last} of 4 and 8 has no meaning"),
        );
    }
    let mixed: [Lanes; 2] = [(ty::i8, 8), bytes];
    with(
        "mixed-shuffle",
        &mixed,
        &|it| vector::shuffle(it[0].clone(), it[1].clone(), &[0; 8]),
        "`u8` is given for a `i8`",
    );
    with(
        "mixed-shuffle-by",
        &mixed,
        &|it| vector::shuffle_by(it[0].clone(), it[1].clone(), it[1].clone()),
        "`u8` is given for a `i8`",
    );
    with(
        "shuffle-by-floats",
        &[floats, bytes],
        &|it| vector::shuffle_by(it[1].clone(), it[1].clone(), it[0].clone()),
        "Float(Binary32) as the number of a lane has no meaning",
    );
    let all = || mask::set_bits(constant(ty::u8(), 0xff));
    with(
        "gather-from-one",
        &[bytes],
        &|it| vector::gather(all(), constant(ty::u64(), 0), it[0].clone()),
        "an access through `<8 x i64>` has no meaning",
    );
    with(
        "load-from-many",
        &[(ty::raw, 8), bytes],
        &|it| vector::masked_load(all(), it[0].clone(), it[1].clone()),
        "an access through `<8 x ptr>` has no meaning",
    );
    with(
        "other-fallback",
        &mixed,
        &|it| vector::masked_load(all(), constant(ty::raw(), 0), it[0].clone()),
        "`i8` is given for a `u8`",
    );
    with(
        "reinterpret-size",
        &[(ty::u8, 16), bytes],
        &|it| vector::reinterpret(it[0].clone()),
        "16 bytes as 8 others has no meaning",
    );
    let words: Lanes = (ty::u32, 8);
    with(
        "sha256-state",
        &[(ty::u32, 4), words],
        &|it| vector::sha256_rounds(it[0].clone(), it[0].clone()),
        "SHA-256 of `<4 x i32>` for 8 words has no meaning",
    );
    with(
        "sha256-signs",
        &[(ty::i32, 16), (ty::u32, 4)],
        &|it| vector::sha256_schedule(it[0].clone()),
        "SHA-256 of `<16 x i32>` for 16 words has no meaning",
    );
    with(
        "sha256-result",
        &[(ty::u32, 16), words],
        &|it| vector::sha256_schedule(it[0].clone()),
        "4 words of SHA-256 as `<8 x i32>` has no meaning",
    );
}

#[test]
fn an_unknown_system_call() {
    let mut bad = empty();
    bad.set(
        ty::i64(),
        rvalue::intrinsic(intrinsic::system_call("reboot"), &[]),
    );
    // The runtime's source has this, but not as a call.
    bad.set(
        ty::i64(),
        rvalue::intrinsic(intrinsic::system_call("name"), &[]),
    );
    refuses(
        "system-call",
        &[app(bad).file()],
        &["in `app::bad`", "`reboot`", "`name`"],
    );
}

#[test]
fn floats_of_another_type_than_a_result_has() {
    let with = |name: &str, result: Code, value: Code, expected: &str| {
        let mut bad = empty();
        bad.set(result, value);
        refuses(name, &[app(bad).file()], &["in `app::bad`", expected]);
    };
    let (float, maybe) = (|| constant(ty::f64(), 0), || constant(ty::maybe_f64(), 0));
    let short = || constant(ty::f32(), 0);
    let without_bits = "`MaybeNan(Binary64)` is given for a `Float(Binary64)`";
    let with_bits = "`Float(Binary64)` is given for a `MaybeNan(Binary64)`";
    let operators = [
        ("add", binary::add as fn(u8) -> Code),
        ("sub", binary::sub),
        ("mul", binary::mul),
        ("div", binary::div),
        ("rem", binary::rem),
        ("min", binary::min),
        ("max", binary::max),
        ("minimum", binary::minimum),
        ("maximum", binary::maximum),
    ];
    for (name, operator) in operators {
        let of = |mode: u8, a: Code, b: Code| rvalue::binary(operator(mode), ty::f64(), a, b);
        for (index, (a, b)) in [(float(), maybe()), (maybe(), float()), (maybe(), maybe())]
            .into_iter()
            .enumerate()
        {
            let name = |kind: &str| format!("float-{name}-{kind}-{index}");
            let strict = of(STRICT, a.clone(), b.clone());
            with(&name("strict"), ty::f64(), strict, without_bits);
            with(&name("any"), ty::maybe_f64(), of(ANY_NAN, a, b), with_bits);
        }
        let plain = of(STRICT, float(), float());
        with(&format!("float-{name}"), ty::maybe_f64(), plain, with_bits);
    }
    let all = |mode: u8, [a, b, c]: [Code; 3]| rvalue::mul_add(mode, ty::f64(), a, b, c);
    for place in 0..3 {
        let mut operands = [float(), float(), float()];
        operands[place] = maybe();
        let strict = all(STRICT, operands.clone());
        with(
            &format!("float-mul-add-{place}"),
            ty::f64(),
            strict,
            without_bits,
        );
        let any = all(ANY_NAN, operands.clone());
        with(
            &format!("float-any-mul-add-{place}"),
            ty::maybe_f64(),
            any,
            with_bits,
        );
        operands[place] = short();
        let mixed = all(STRICT, operands);
        with(
            &format!("float-formats-of-three-{place}"),
            ty::f64(),
            mixed,
            "floats of two formats",
        );
    }
    let root = |mode: u8| rvalue::unary(unary::sqrt(mode), ty::maybe_f64(), maybe());
    with("float-root", ty::f64(), root(STRICT), without_bits);
    with("float-any-root", ty::maybe_f64(), root(ANY_NAN), with_bits);
    let up = |mode: u8| rvalue::unary(unary::ceil(mode), ty::maybe_f64(), maybe());
    with("float-up", ty::f64(), up(STRICT), without_bits);
    with("float-any-up", ty::maybe_f64(), up(ANY_NAN), with_bits);
    let fixed = rvalue::unary(unary::canonical(), ty::maybe_f64(), maybe());
    with("float-canonical", ty::maybe_f64(), fixed, with_bits);
    let chosen = |value: Code| rvalue::choose_bits(BINARY64, value);
    with("float-chosen", ty::maybe_f64(), chosen(maybe()), with_bits);

    let has_bits = "chooses bits for a Float(Binary64) as a Binary64";
    with("float-chosen-twice", ty::f64(), chosen(float()), has_bits);
    let mixed = rvalue::binary(binary::add(STRICT), ty::f64(), float(), short());
    with("float-formats", ty::f64(), mixed, "floats of two formats");

    // The same holds in each lane of a vector, and for what its lanes add up to.
    let sum = |name: &str, lane: fn() -> Code, added: Code, expected: &str| {
        let mut bad = empty();
        let own = bad.ty(term::simd(lane(), 2));
        let start = copy(bad.variable(own.clone()));
        let sum = rvalue::binary(binary::add(STRICT), lane(), start, added);
        bad.set_vector(own, vector::each_lane(sum));
        refuses(name, &[app(bad).file()], &["in `app::bad`", expected]);
    };
    sum("float-lanes", ty::f64, maybe(), without_bits);
    let fold = |name: &str, lane: Code, start: Code, result: Code, expected: &str| {
        let mut bad = empty();
        let own = bad.ty(term::simd(lane, 2));
        let source = copy(bad.variable(own));
        bad.set_vector(result, vector::fold(binary::add(STRICT), start, source));
        refuses(name, &[app(bad).file()], &["in `app::bad`", expected]);
    };
    let (plain, without) = (ty::f64, ty::maybe_f64);
    fold("float-fold", without(), float(), plain(), without_bits);
    fold("float-fold-start", plain(), maybe(), plain(), without_bits);
    fold("float-fold-plain", plain(), float(), without(), with_bits);
}

#[test]
fn a_type_that_is_not_declared() {
    let mut bad = empty();
    let missing = bad.ty(term::named(id("app::Missing"), &[]));
    bad.set(ty::u64(), rvalue::size_of(missing));
    refuses(
        "type",
        &[app(bad).file()],
        &["in `app::bad`", "no type is declared"],
    );

    // Its layout is missing for another reason than its depth, which only aborts when it runs.
    let mut app_with_wrapper = Crate::new("app");
    let wrapper = app_with_wrapper.structure("Wrapper", 1, &[], &[ty::term(0)]);
    let mut bad = empty();
    let missing = bad.term(term::named(id("app::Missing"), &[]));
    let around = bad.ty(term::named(wrapper, &[missing]));
    bad.variable(around);
    refuses(
        "held-type",
        &[app_with(app_with_wrapper, bad).file()],
        &["in `app::bad`", "no type is declared"],
    );
}

/// Code that has a table finds what is after the parts by how many there are.
#[test]
fn a_trait_whose_impls_have_other_parts() {
    let mut own = healthy();
    for (name, parts) in [("one", vec![0]), ("two", vec![0, 0])] {
        let it = Impl {
            trait_id: own.id("Trait"),
            terms: vec![term::of(ty::u8())],
            parts,
            ..Impl::default()
        };
        own.implement(name, it);
    }
    let expected = "`app::two` has 2 parts, but another impl of `#";
    refuses("parts", &[own.file()], &[expected, "has 1"]);
}

/// A constant that is an argument of the impl is a `usize`.
#[test]
fn a_number_that_is_read_as_another_type() {
    let mut own = Crate::new("app");
    let it = Impl {
        trait_id: own.id("Trait"),
        generics: 1,
        constants: vec![impl_constant::parameter(0)],
        ..Impl::default()
    };
    let (trait_id, it) = (it.trait_id, own.implement("impl", it));
    let mut bad = empty();
    let number = bad.term(term::number(1));
    let witness = bad.term(term::witness(it, &[number]));
    let local = bad.variable(ty::boolean());
    let read = statement::read_constant(local, known(witness), trait_id, 0);
    bad.add(read);
    let expected = ["in `app::bad`", "`u64` is given for a `Bool`"];
    refuses("number-type", &[app_with(own, bad).file()], &expected);
}

/// Only the code for one of several tables may have a value of another type than it needs. A generic function is no such code.
#[test]
fn a_value_of_another_type_in_a_generic_function() {
    let mut own = Crate::new("app");
    let mut generic = Builder::new(&[], ty::u8());
    generic.function.generics = 1;
    let local = generic.variable(ty::boolean());
    generic.add(statement::assign(
        local,
        rvalue::operand(constant(ty::u64(), 1)),
    ));
    let generic = own.function("generic", generic.done());
    let mut bad = empty();
    let byte = bad.term(term::of(ty::u8()));
    bad.call(ty::u8(), function(generic, &[known(byte)]), &[]);
    let expected = ["in `app::generic`", "`u64` is given for a `Bool`"];
    refuses("generic-type", &[app_with(own, bad).file()], &expected);
}

/// A scope may give a generic function the witness of a table that never gets there. The program is refused as soon as other code
/// gives it that one too, here by another generic function.
#[test]
fn a_value_of_another_type_where_not_only_a_scope_leads() {
    let mut own = Crate::new("app");
    let [taking, tables] = ["Taking", "Tables"].map(|name| own.id(name));
    let take = Builder::new(&[ty::u64()], ty::u64());
    let take = own.function("take", take.give(copy(0)));
    let witness = Impl {
        trait_id: taking,
        methods: vec![(take, vec![])],
        ..Impl::default()
    };
    let witness = own.implement("taking", witness);
    let table = Impl {
        trait_id: tables,
        terms: vec![term::witness(witness, &[])],
        parts: vec![0],
        ..Impl::default()
    };
    let table = own.implement("table", table);
    let mut inner = Builder::new(&[], ty::u64());
    inner.function.generics = 1;
    let byte = constant(ty::u8(), 7);
    let result = inner.call(ty::u64(), method(known(0), taking, 0, &[]), &[byte]);
    let inner = own.function("inner", inner.give(result));
    let mut outer = Builder::new(&[], ty::u64());
    outer.function.generics = 1;
    let result = outer.call(ty::u64(), function(inner, &[known(0)]), &[]);
    let outer = own.function("outer", outer.give(result));

    let mut bad = empty();
    let given = bad.term(term::witness(table, &[]));
    let given = bad.set(ty::non_null(), rvalue::table_pointer(given));
    let result = bad.variable(ty::u64());
    let call = statement::call(result, function(inner, &[known(1)]), &[]);
    bad.add(statement::with_witness(
        given,
        tables,
        &[term::part(0, 0)],
        &[],
        &[call],
    ));
    let witness = bad.term(term::witness(witness, &[]));
    bad.call(ty::u64(), function(outer, &[known(witness)]), &[]);
    let expected = ["in `app::inner`", "`u8` is given for a `u64`"];
    refuses("led-to", &[app_with(own, bad).file()], &expected);
}

/// An `asm fn` whose reference isn't there is one. Its machine code is of another processor.
#[test]
fn functions_with_no_body() {
    let mut own = Crate::new("app");
    let missing = own.function_without_body("missing");
    let mut bad = empty();
    bad.call(ty::unit(), function(missing, &[]), &[]);
    bad.call(ty::unit(), function(id("other::unheard_of"), &[]), &[]);
    let expected = [
        "in `app::bad`",
        "no body is given for `app::missing`",
        "no body is given for `#",
    ];
    refuses("no-body", &[app_with(own, bad).file()], &expected);
    refuses(
        "no-main",
        &[Crate::new("app").file()],
        &["error: the crate `app` has no `main` that starts the program"],
    );
}

#[test]
fn a_function_that_is_only_named_as_an_import_is() {
    let mut own = Crate::new("app");
    let missing = own.function_without_body("codec::adapter");
    let mut bad = empty();
    bad.call(ty::unit(), function(missing, &[]), &[]);
    let expected = [
        "in `app::bad`",
        "no body is given for `app::codec::adapter`",
    ];
    refuses("adapter", &[app_with(own, bad).file()], &expected);
}

#[test]
fn a_function_with_endless_copies() {
    // Each copy needs two more, of larger types. So they are too many long before a type is too deep.
    let mut own = Crate::new("app");
    let one = own.structure("One", 1, &[], &[ty::u8()]);
    let two = own.structure("Two", 1, &[], &[ty::u8()]);
    let mut branching = Builder::new(&[], ty::unit());
    branching.function.generics = 1;
    let next = [one, two].map(|it| branching.term(term::named(it, &[0])));
    for term in next {
        let named = function(id("app::branching"), &[known(term)]);
        branching.call(ty::unit(), named, &[]);
    }
    let branching = own.function("branching", branching.give(support::encode::unit()));
    let mut bad = empty();
    let first = bad.term(term::of(ty::u8()));
    bad.call(ty::unit(), function(branching, &[known(first)]), &[]);
    let expected = ["in `app::branching`", "would need more than 262144 copies"];
    refuses("copies", &[app_with(own, bad).file()], &expected);
}

#[test]
fn a_function_with_scopes_inside_scopes() {
    let with = |depth: usize| {
        let mut own = Crate::new("app");
        let trait_id = own.id("Shape");
        for name in ["one", "two"] {
            let it = Impl {
                trait_id,
                terms: vec![term::of(ty::u64())],
                ..Impl::default()
            };
            own.implement(name, it);
        }
        let mut nested = Builder::new(&[ty::non_null()], ty::unit());
        let mut inner = Vec::new();
        for _ in 0..depth {
            inner = vec![statement::with_witness(copy(0), trait_id, &[], &[], &inner)];
        }
        for it in inner {
            nested.add(it);
        }
        let nested = own.function("nested", nested.give(support::encode::unit()));
        let mut it = empty();
        let witnesses = ["app::one", "app::two"].map(|name| it.term(term::witness(id(name), &[])));
        for witness in witnesses {
            let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
            it.call(ty::unit(), function(nested, &[]), &[table]);
        }
        app_with(own, it).file()
    };
    // Ten need 2,046 copies, and forty need 2^41.
    support::modules("refused-few-scopes", "app", &[with(10)]);
    let expected = ["in `app::nested`", "has too many `dyn`s open at once"];
    refuses("many-scopes", &[with(40)], &expected);
}

#[test]
fn a_main_with_another_signature() {
    for (name, parameters, result) in [
        ("takes", vec![ty::u8()], ty::u8()),
        ("gives", vec![], ty::unit()),
    ] {
        let mut own = Crate::new("app");
        own.function(
            "main",
            Builder::new(&parameters, result.clone()).give(constant(result, 0)),
        );
        refuses(
            &format!("main-{name}"),
            &[own.file()],
            &["in `app::main`", "takes nothing and returns a u8"],
        );
    }
}

#[test]
fn statics_that_are_missing_or_broken() {
    let with = |initial: Option<(Vec<Code>, Code, Code)>| {
        let mut own = Crate::new("app");
        if let Some((terms, ty, initial)) = initial {
            own.statics("STATIC", &terms, ty, initial, false);
        }
        let mut bad = empty();
        bad.set(ty::raw(), rvalue::static_pointer(id("app::STATIC")));
        app_with(own, bad).file()
    };
    refuses(
        "no-static",
        &[with(None)],
        &["in `app::bad`", "no static is declared"],
    );
    let pair = vec![term::array(ty::u16(), 2)];
    let one = initial::aggregate(ty::term(0), 0, &[initial::scalar(ty::u16(), 1)]);
    refuses(
        "few-fields",
        &[with(Some((pair, ty::term(0), one)))],
        &["in `app::STATIC`", "1 fields"],
    );
    let larger = initial::scalar(ty::u64(), 1);
    refuses(
        "larger",
        &[with(Some((vec![], ty::u8(), larger)))],
        &["in `app::STATIC`", "of the type `u64` is given for a `u8`"],
    );
    // None of these is a value of the type that is wanted.
    let bytes = || vec![term::array(ty::u16(), 2)];
    let cases = [
        (
            "large-number",
            vec![],
            ty::u8(),
            initial::scalar(ty::u8(), 256),
            "no constant of the type `u8` is 256",
        ),
        (
            "large-bool",
            vec![],
            ty::boolean(),
            initial::scalar(ty::boolean(), 2),
            "no constant of the type `Bool` is 2",
        ),
        (
            "null",
            vec![],
            ty::non_null(),
            initial::scalar(ty::non_null(), 0),
            "no constant of the type `NonNull` is 0",
        ),
        (
            "address",
            vec![],
            ty::u64(),
            initial::pointer(id("app::STATIC"), 0),
            "is an address, but `u64` is wanted",
        ),
        (
            "function-address",
            vec![],
            ty::u64(),
            initial::function(id("app::bad"), &[]),
            "is an address, but `u64` is wanted",
        ),
        (
            "string",
            bytes(),
            ty::term(0),
            initial::string(ty::term(0), b"ab"),
            "of the type `u8` is given for a `u16`",
        ),
        (
            "element",
            bytes(),
            ty::term(0),
            initial::repeat(ty::term(0), 2, initial::scalar(ty::u8(), 1)),
            "of the type `u8` is given for a `u16`",
        ),
    ];
    for (name, terms, ty, initial, expected) in cases {
        refuses(
            &format!("static-{name}"),
            &[with(Some((terms, ty, initial)))],
            &["in `app::STATIC`", expected],
        );
    }
    // A type past a limit has no abort to stand for it here, since nothing runs.
    let huge = vec![term::array(ty::u8(), 1 << 63)];
    let expected = ["in `app::STATIC`", "too large or nests too deeply"];
    refuses(
        "huge",
        &[with(Some((
            huge,
            ty::term(0),
            initial::scalar(ty::unit(), 0),
        )))],
        &expected,
    );
}

#[test]
fn thread_locals_that_are_missing_or_too_large() {
    let with = |own: Crate| {
        let mut bad = empty();
        bad.set(ty::raw(), rvalue::thread_local_pointer(id("app::LOCAL")));
        app_with(own, bad).file()
    };
    refuses(
        "no-local",
        &[with(Crate::new("app"))],
        &["in `app::bad`", "no thread local is declared"],
    );
    let mut own = Crate::new("app");
    own.thread_local("LOCAL", &[term::array(ty::u8(), 1 << 63)], ty::term(0));
    refuses(
        "huge-local",
        &[with(own)],
        &["in `app::bad`", "too large or nests too deeply"],
    );
}

#[test]
fn variables_that_the_linker_can_not_place() {
    // More than this ends on macOS before it starts, though the linker takes it.
    let most: u64 = 1984 << 20;
    let bytes = |size: u64| [term::array(ty::u8(), size)];
    let mut own = Crate::new("app");
    let large = own.thread_local("LOCAL", &bytes(most + 1), ty::term(0));
    let mut bad = empty();
    bad.set(ty::raw(), rvalue::thread_local_pointer(large));
    let expected = ["in `app::bad`", "can't have 2080374785 bytes"];
    refuses("large-local", &[app_with(own, bad).file()], &expected);

    // The value repeats, so that nothing takes as much memory here.
    let with = |size: u64| {
        let mut own = Crate::new("app");
        let zeros = initial::repeat(ty::term(0), size, initial::scalar(ty::u8(), 0));
        let large = own.statics("STATIC", &bytes(size), ty::term(0), zeros, false);
        let mut it = empty();
        it.set(ty::raw(), rvalue::static_pointer(large));
        app_with(own, it).file()
    };
    let expected = ["in `app::STATIC`", "can't have 2080374785 bytes"];
    refuses("large-static", &[with(most + 1)], &expected);
    support::modules("refused-largest-static", "app", &[with(most)]);

    for (align, is_fine) in [(1 << 14, true), (1 << 15, false)] {
        let mut own = Crate::new("app");
        let repr = Repr {
            align,
            ..Repr::default()
        };
        let aligned = own.ty("Aligned", 0, &[], &[vec![ty::u64()]], repr);
        let initial = initial::aggregate(ty::term(0), 0, &[initial::scalar(ty::u64(), 1)]);
        let terms = [term::named(aligned, &[])];
        let aligned = own.statics("STATIC", &terms, ty::term(0), initial, false);
        let mut it = empty();
        it.set(ty::raw(), rvalue::static_pointer(aligned));
        let file = app_with(own, it).file();
        if is_fine {
            support::modules("refused-aligned-less", "app", &[file]);
        } else {
            let expected = ["in `app::STATIC`", "can't align a variable to 32768 bytes"];
            refuses("aligned", &[file], &expected);
        }
    }
}

#[test]
fn a_function_that_only_another_crate_has() {
    let helper = empty().done();
    let mut own = Crate::new("app");
    let linked = own.linked("other::helper", helper.clone());
    let mut bad = empty();
    bad.call(ty::u8(), function(linked, &[]), &[]);
    let file = app_with(own, bad).file();
    // The file of the other crate has the body. What this one has of the function is only for its name.
    let expected = ["in `app::bad`", "no body is given for `other::helper`"];
    refuses("linked", std::slice::from_ref(&file), &expected);
    let mut other = Crate::new("other");
    other.function("helper", helper);
    support::modules("refused-linked-less", "app", &[file, other.file()]);
}

#[test]
fn all_that_is_wrong_is_reported_at_once() {
    let mut own = Crate::new("app");
    let mut also_bad = empty();
    also_bad.set(
        ty::i64(),
        rvalue::intrinsic(intrinsic::system_call("reboot"), &[]),
    );
    let also_bad = own.function("also_bad", also_bad.done());
    let mut bad = empty();
    let missing = bad.ty(term::named(id("app::Missing"), &[]));
    bad.set(ty::u64(), rvalue::size_of(missing));
    bad.call(ty::u8(), function(also_bad, &[]), &[]);
    let expected = [
        "in `app::bad`: no type is declared",
        "in `app::also_bad`: the system call",
    ];
    refuses("several", &[app_with(own, bad).file()], &expected);
}

#[test]
fn two_items_with_one_id() {
    let mut own = healthy();
    own.structure("bad", 0, &[], &[]);
    refuses("same-id", &[own.file()], &["`app::bad`", "same id"]);

    // The same function in two files.
    let mut other = healthy();
    (other.hash, other.used) = (1, Vec::new());
    let mut renamed = Crate::new("other");
    renamed.linked("other::nothing", empty().done());
    let other = renamed.file_with_items(other.items());
    refuses(
        "same-function",
        &[healthy().file(), other],
        &["`app::", "same id"],
    );
}

#[test]
fn crates_of_other_versions() {
    let app = |used: &[(&str, u64)]| {
        let mut app = healthy();
        app.used = used.iter().map(|it| (it.0.into(), it.1)).collect();
        app.file()
    };
    let library = Crate::new("library");
    let used = [("library", library.hash)];
    support::modules(
        "refused-versions-less",
        "app",
        &[app(&used), library.file()],
    );
    let mut newer = Crate::new("library");
    newer.hash += 1;
    refuses(
        "older-library",
        &[app(&used), newer.file()],
        &[
            "0.bodies was compiled with another version of the crate `library` than",
            "1.bodies",
        ],
    );
    // The larger file is read first, but it is still the second.
    refuses(
        "older-library-first",
        &[newer.file(), app(&used)],
        &[
            "1.bodies was compiled with another version of the crate `library` than",
            "0.bodies",
        ],
    );
    refuses(
        "no-library",
        &[app(&used)],
        &["0.bodies uses the crate `library`, whose file isn't given"],
    );
    refuses(
        "two-libraries",
        &[app(&used), library.file(), newer.file()],
        &["1.bodies and", "2.bodies are both of the crate `library`"],
    );
}

/// The crate `app`, with a thread local of this type. It isn't used, but it is read.
fn with_type(ty: &[u8]) -> Vec<u8> {
    let mut own = healthy();
    own.thread_local("LOCAL", &[], Code(ty.to_vec()));
    own.file()
}

#[test]
fn items_that_are_not_mir() {
    refuses(
        "variant",
        &[with_type(&[77])],
        &["in `app::LOCAL`", "Ty has no variant 77"],
    );
    refuses(
        "left-in-item",
        &[with_type(&[6, 3, 0])],
        &["in `app::LOCAL`", "1 bytes are left over"],
    );
    let of_static = |name: &str, terms: &[Code], initial: Code, expected: &str| {
        let mut own = healthy();
        own.statics("STATIC", terms, ty::u64(), initial, false);
        refuses(name, &[own.file()], &["in `app::STATIC`", expected]);
    };
    // A term that is a type and a byte more, in a list that says that it has one term.
    let longer = Code([term::of(ty::u64()).0, vec![0]].concat());
    let zero = initial::scalar(ty::u64(), 0);
    of_static("left-in-list", &[longer], zero, "1 bytes are left over");
    let scalar = Code([vec![0], ty::u64().0, vec![3]].concat());
    of_static("wide", &[], scalar, "u128 has no variant 3");

    let mut own = healthy();
    let repr = Repr {
        discriminants: vec![0x1234_5678_9abc_def0],
        ..Repr::default()
    };
    own.ty("Enum", 0, &[], &[vec![]], repr);
    let number = 0x1234_5678_9abc_def0u64.to_le_bytes();
    let items = own.items();
    let at = items.windows(8).position(|part| part == number).unwrap();
    let mut large = items.clone();
    large[at + 7] = 0xff;
    let expected = ["in `app::Enum`", "doesn't fit in an i64"];
    refuses("i64", &[own.file_with_items(large)], &expected);
    // The byte before the number is whether it is negative.
    let mut unsure = items.clone();
    unsure[at - 1] = 2;
    let expected = ["in `app::Enum`", "2 was given for a bool"];
    refuses("bool", &[own.file_with_items(unsure)], &expected);

    let mut longer = items.clone();
    longer.push(0);
    refuses(
        "left-in-items",
        &[own.file_with_items(longer)],
        &["0.bodies: 1 bytes are left over"],
    );
    let at = items.windows(9).position(|part| part == b"app::Enum");
    let mut name = items;
    name[at.unwrap()] = 0xff;
    refuses(
        "name",
        &[own.file_with_items(name)],
        &["0.bodies: a name isn't UTF-8"],
    );
}

#[test]
fn a_directory_that_can_not_be_there() {
    let file = healthy().file();
    let start = file.len() - 24;
    let with = |own: u32, with_pages: u32| {
        let mut file = file[..start].to_vec();
        for length in [own, with_pages] {
            file.extend(with_checksum(length.to_le_bytes().to_vec()));
        }
        file
    };
    assert!(with(0, 0) == file);
    let longer = "the directory is longer than the file";
    refuses("long-directory", &[with(9, start as u32)], &[longer]);
    // The pages and the directory have 29 bytes with its checksum.
    let mut file = healthy().file_with_directory(b"some pages", b"a directory");
    let own = file.len() - 24..file.len() - 12;
    file.splice(own, with_checksum(30u32.to_le_bytes().to_vec()));
    let longer = "the directory is longer than itself with its pages";
    refuses("few-pages", &[file], &[longer]);
}

/// The file of a healthy crate, with other bytes where it says which versions it was made from.
fn with_versions(change: impl FnOnce(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let file = healthy().file();
    let start = file.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    let length = u64::from_le_bytes(file[start..start + 8].try_into().unwrap()) as usize;
    let end = start + 8 + length;
    let versions = with_checksum(change(&file[start + 8..end - 8]));
    [
        &file[..start],
        &(versions.len() as u64).to_le_bytes(),
        &versions,
        &file[end..],
    ]
    .concat()
}

#[test]
fn versions_with_more_than_two_lists() {
    let longer = with_versions(|versions| [versions, &[0]].concat());
    let expected = "0.bodies: 1 bytes are left over";
    refuses("versions-left", &[longer], &[expected]);
}

#[test]
fn a_file_that_is_of_no_crate() {
    let nameless = with_versions(|_| vec![0, 0]);
    let expected = "0.bodies doesn't say which crate it is of";
    refuses("nameless", &[nameless], &[expected]);
}

#[test]
fn crates_that_files_can_not_be_named_after() {
    let with = |names: &[&str]| {
        let mut files = Vec::new();
        let mut main = empty();
        for name in names {
            let mut own = Crate::new(name);
            let helper = own.function("helper", empty().done());
            main.call(ty::u8(), function(helper, &[]), &[]);
            files.push(own.file());
        }
        let mut own = Crate::new("app");
        own.function("main", main.done());
        files.push(own.file());
        files
    };
    support::modules("refused-names-less", "app", &with(&["one", "two-3_4"]));
    // The last two would be one file on most disks of a Mac.
    for (number, (names, bad)) in [
        (vec!["../up"], "../up"),
        (vec!["a.b"], "a.b"),
        (vec![""], ""),
        (vec!["same", "Same"], "Same"),
    ]
    .iter()
    .enumerate()
    {
        let expected = format!("no file can be named after the crate `{bad}`");
        refuses(&format!("name-{number}"), &with(names), &[&expected]);
    }
}

#[test]
fn nesting_past_a_limit() {
    let mut deepest = healthy();
    deepest.max_type_depth = 1024;
    support::modules("refused-deepest-less", "app", &[deepest.file()]);
    deepest.max_type_depth = 1025;
    let expected = ["0.bodies", "1025 deep", "no more than 1024"];
    refuses("type-depth", &[deepest.file()], &expected);

    // A function's body is a list itself.
    const MOST: usize = 1 << 15;
    let inner = statement::give(constant(ty::u8(), 0));
    let block = &statement::block(&[]).0[..1];
    let with_blocks = |levels: usize| {
        let mut own = Crate::new("app");
        let mut main = Builder::new(&[], ty::u8());
        main.add(nested(block, levels, &inner));
        own.function("main", main.function);
        own.file()
    };
    support::modules("refused-blocks-less", "app", &[with_blocks(MOST - 1)]);
    let expected = ["in `app::main`", "nested more than 32768 deep"];
    refuses("blocks", &[with_blocks(MOST)], &expected);

    let with_constants = |levels: usize| {
        let mut own = Crate::new("app");
        // The list ends the constant, and what comes before says that it is an aggregate.
        let none = initial::aggregate(ty::term(0), 0, &[]).0;
        let ahead = &none[..none.len() - 1];
        let zero = initial::scalar(ty::u8(), 0);
        let initial = nested(ahead, levels, &zero);
        own.statics(
            "STATIC",
            &[term::array(ty::u8(), 1)],
            ty::term(0),
            initial,
            false,
        );
        let mut bad = empty();
        bad.set(ty::raw(), rvalue::static_pointer(id("app::STATIC")));
        app_with(own, bad).file()
    };
    // No type is that deep, so this is refused for that once it is read.
    let expected = ["in `app::STATIC`", "is given for a `u8`"];
    refuses("constants-less", &[with_constants(MOST)], &expected);
    let expected = ["in `app::STATIC`", "nested more than 32768 deep"];
    refuses("constants", &[with_constants(MOST + 1)], &expected);
}

#[test]
fn every_file_that_can_not_be_read() {
    let cut = healthy().file()[..100].to_vec();
    refuses(
        "files",
        &[cut.clone(), healthy().file(), b"\x7fELF".to_vec()],
        &["0.bodies: ", "2.bodies: "],
    );
}

#[test]
fn modules_that_can_not_be_written() {
    // The function of the first crate is longer than the largest file that this process may write. That of the
    // second isn't.
    let mut other = Crate::new("other");
    let helper = other.function("helper", empty().done());
    let mut own = Crate::new("app");
    let mut main = Builder::new(&[], ty::u8());
    main.call(ty::u8(), function(helper, &[]), &[]);
    for n in 0..2000 {
        let sum = rvalue::binary(
            support::encode::binary::add(support::encode::WRAPPING),
            ty::u64(),
            constant(ty::u64(), n),
            constant(ty::u64(), n),
        );
        main.set(ty::u64(), sum);
    }
    own.function("main", main.give(constant(ty::u8(), 0)));
    let folder = support::folder("refused-large-module");
    let paths = [("0.bodies", own), ("1.bodies", other)].map(|(name, it)| {
        let path = folder.join(name);
        std::fs::write(&path, it.file()).unwrap();
        path
    });
    let output = folder.join("ir");
    // The shell counts in blocks of 512 bytes. A process that ignores the signal gets an error instead.
    let script = "trap '' XFSZ; ulimit -f 64; exec \"$0\" ir app \"$@\"";
    let mut command = std::process::Command::new("sh");
    command.args(["-c", script, env!("CARGO_BIN_EXE_translate")]);
    let result = command.arg(&output).args(&paths).output().unwrap();
    let said = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{said}");
    assert!(said.contains("app.000.ll: "), "{said}");
    assert!(!said.contains("other.000.ll"), "{said}");
    assert!(
        files_in(&output).is_empty(),
        "a part of the program is left"
    );
}

/// Here it is known which witness it is, and so the program is damaged. In code for the witnesses of tables it may only be that
/// no table with this one gets there (`one_trait_for_several_dyns` in `support/cases.rs`).
#[test]
fn a_witness_that_lacks_what_it_is_asked_for() {
    let mut own = Crate::new("app");
    let [this, other] = ["This", "Other"].map(|name| own.id(name));
    let result = own.function("result", Builder::new(&[], ty::u8()).done());
    let it = Impl {
        trait_id: this,
        methods: vec![(result, vec![])],
        ..Impl::default()
    };
    let witness = own.implement("only", it);
    let mut main = Builder::new(&[], ty::u8());
    let witness = main.term(term::witness(witness, &[]));
    main.call(ty::u8(), method(known(witness), other, 0, &[]), &[]);
    main.call(ty::u8(), method(known(witness), this, 1, &[]), &[]);
    let read = main.variable(ty::u8());
    main.add(statement::read_constant(read, known(witness), this, 0));
    own.function("main", main.done());
    refuses(
        "misfit",
        &[own.file()],
        &[
            "in `app::main`",
            "has no method 0 of",
            "has no method 1 of",
            "has no constant 0 of",
        ],
    );
}

#[test]
fn malformed_functions() {
    type Make = fn(&mut Builder);
    let cases: [(&str, &str, Make); 22] = [
        ("other-copy", "type `u64` is given for a `u8`", |it| {
            let from = copy(it.variable(ty::u64()));
            it.set(ty::u8(), rvalue::operand(from));
        }),
        ("other-load", "type `u16` is given for a `u8`", |it| {
            let place = support::encode::place(constant(ty::raw(), 8), ty::u16(), &[]);
            it.set(ty::u8(), rvalue::load(place));
        }),
        ("later-term", "which doesn't come before it", |it| {
            it.term(term::of(ty::term(1)));
            it.term(term::of(ty::u8()));
        }),
        ("own-term", "which doesn't come before it", |it| {
            it.term(term::array(ty::term(0), 1));
        }),
        (
            "large-number",
            "no constant of the type `u8` is 300",
            |it| {
                it.set(ty::u8(), rvalue::operand(constant(ty::u8(), 300)));
            },
        ),
        ("large-bool", "no constant of the type `Bool` is 2", |it| {
            it.set(ty::boolean(), rvalue::operand(constant(ty::boolean(), 2)));
        }),
        ("large-unit", "no constant of the type `Unit` is 1", |it| {
            it.set(ty::unit(), rvalue::operand(constant(ty::unit(), 1)));
        }),
        ("large-float", "no constant of the type `Float(", |it| {
            it.set(ty::f32(), rvalue::operand(constant(ty::f32(), 1 << 32)));
        }),
        ("array", "no constant of the type `[u8; 3]` is 0", |it| {
            let array = it.ty(term::array(ty::u8(), 3));
            it.set(array.clone(), rvalue::operand(constant(array, 0)));
        }),
        (
            "uninit",
            "no constant of the type `MaybeUninit<u8>` is 5",
            |it| {
                let own = it.ty(term::uninit(ty::u8()));
                it.set(own.clone(), rvalue::operand(constant(own, 5)));
            },
        ),
        ("few-fields", "with 1 fields", |it| {
            let array = it.ty(term::array(ty::u8(), 3));
            let one = constant(ty::u8(), 1);
            it.set(array.clone(), rvalue::construct(array, 0, &[one]));
        }),
        ("no-variant", "the variant 1", |it| {
            let array = it.ty(term::array(ty::u8(), 1));
            let one = constant(ty::u8(), 1);
            it.set(array.clone(), rvalue::construct(array, 1, &[one]));
        }),
        ("other-field", "type `u16` is given for a `u8`", |it| {
            let array = it.ty(term::array(ty::u8(), 1));
            let one = constant(ty::u16(), 1);
            it.set(array.clone(), rvalue::construct(array, 0, &[one]));
        }),
        ("other-lane", "type `u16` is given for a `u8`", |it| {
            let pair = it.ty(term::simd(ty::u8(), 2));
            let one = constant(ty::u16(), 1);
            it.set(
                pair.clone(),
                rvalue::construct(pair, 0, &[one.clone(), one]),
            );
        }),
        ("other-result", "type `u64` is given for a `u8`", |it| {
            it.set(ty::u8(), rvalue::size_of(ty::u8()));
        }),
        ("cast-to-unit", "casts a number to `Unit`", |it| {
            let one = constant(ty::u8(), 1);
            it.set(ty::unit(), rvalue::cast(ty::u8(), ty::unit(), one));
        }),
        ("vector", "a vector is given for a number", |it| {
            let pair = it.ty(term::simd(ty::u8(), 2));
            let pair = copy(it.variable(pair));
            let sum = rvalue::unary(support::encode::unary::not(), ty::u8(), pair);
            it.set(ty::u8(), sum);
        }),
        ("local", "no local 9", |it| {
            it.set(ty::u64(), rvalue::operand(copy(9)));
        }),
        ("exit", "leaves 2 blocks", |it| {
            it.add(statement::block(&[statement::exit(2)]));
        }),
        ("term", "no term 3", |it| {
            it.set(ty::u64(), rvalue::size_of(ty::term(3)));
        }),
        ("arguments", "1 generic arguments", |it| {
            let number = it.term(term::number(1));
            it.call(ty::u8(), function(id("app::bad"), &[known(number)]), &[]);
        }),
        (
            "part",
            "type that is only known when the program runs",
            |it| {
                let table = it.set(ty::raw(), rvalue::operand(constant(ty::raw(), 0)));
                it.call(
                    ty::u8(),
                    function(id("app::bad"), &[table_part(table, 0)]),
                    &[],
                );
            },
        ),
    ];
    for (name, expected, make) in cases {
        let mut bad = empty();
        make(&mut bad);
        refuses(
            &format!("malformed-{name}"),
            &[app(bad).file()],
            &["in `app::bad`", expected],
        );
    }
}

#[test]
fn calls_that_are_not_as_the_function_is() {
    // It takes a number and an address, and gives a number.
    let with = |name: &str, result: Code, operands: &[Code], expected: Option<&str>| {
        let mut own = Crate::new("app");
        let helper = Builder::new(&[ty::u32(), ty::non_null()], ty::u16());
        let helper = own.function("helper", helper.give(constant(ty::u16(), 1)));
        let mut it = empty();
        it.call(result, function(helper, &[]), operands);
        let file = app_with(own, it).file();
        match expected {
            Some(expected) => refuses(name, &[file], &["in `app::bad`", expected]),
            None => drop(support::modules(name, "app", &[file])),
        }
    };
    let (number, address) = (constant(ty::u32(), 1), constant(ty::raw(), 8));
    let right = [number.clone(), address.clone()];
    with("call-right", ty::u16(), &right, None);
    let expected = Some("takes 2 values is given 1");
    with("call-few", ty::u16(), &right[..1], expected);
    let more = [right.to_vec(), vec![number.clone()]].concat();
    let expected = Some("takes 2 values is given 3");
    with("call-many", ty::u16(), &more, expected);
    let expected = Some("`RawPointer` is given for a `u32`");
    with("call-swapped", ty::u16(), &[address, number], expected);
    let expected = Some("of the type `u16` is given for a `u8`");
    with("call-result", ty::u8(), &right, expected);
}

#[test]
fn values_of_another_type_than_wanted() {
    // A place has the type that a value is stored as.
    let mut bad = empty();
    let to = support::encode::place(constant(ty::raw(), 8), ty::u32(), &[]);
    bad.add(statement::store(to, constant(ty::u64(), 1)));
    let expected = ["in `app::bad`", "of the type `u64` is given for a `u32`"];
    refuses("store", &[app(bad).file()], &expected);

    let mut own = Crate::new("app");
    let main = Builder::new(&[], ty::u8());
    own.function("main", main.give(constant(ty::u16(), 0)));
    let expected = ["in `app::main`", "of the type `u16` is given for a `u8`"];
    refuses("returned", &[own.file()], &expected);
}

#[test]
fn a_repr_that_makes_no_sense() {
    let with = |name: &str, variants: &[Vec<Code>], repr: Repr, expected: &str| {
        let mut own = Crate::new("app");
        let bad_type = own.ty("Type", 0, &[], variants, repr);
        let mut bad = empty();
        let bad_type = bad.ty(term::named(bad_type, &[]));
        bad.set(ty::u64(), rvalue::size_of(bad_type));
        let expected = format!("the `repr` of `app::Type` has {expected}");
        refuses(
            name,
            &[app_with(own, bad).file()],
            &["in `app::bad`", &expected],
        );
    };
    let pair = [vec![ty::u8(), ty::u8()]];
    for order in [vec![0], vec![0, 0], vec![0, 2], vec![0, 1, 2]] {
        let repr = Repr {
            orders: vec![order],
            ..Repr::default()
        };
        let expected = "an order that isn't one of its fields";
        with("order", &pair, repr, expected);
    }
    for align in [0, 3, 1 << 63] {
        let repr = Repr {
            align,
            ..Repr::default()
        };
        with("align", &pair, repr, "an alignment that nothing can have");
    }
    // The tags are a u8, an i8 and a u128. No tag has the size of the last.
    for (tag, discriminant) in [(0, 256), (0, -129), (5, 256), (4, 0)] {
        let repr = Repr {
            tag: Some(tag),
            discriminants: vec![discriminant],
            ..Repr::default()
        };
        let expected = "a discriminant that its tag has no room for";
        with("tag", &[vec![], vec![]], repr, expected);
    }
    let twice = Repr {
        discriminants: vec![5, 5],
        ..Repr::default()
    };
    let expected = "the same discriminant twice";
    with("twice", &[vec![], vec![]], twice, expected);
    let range = |valid: (u64, u64), align: u64| Repr {
        valid: Some(valid),
        align,
        ..Repr::default()
    };
    let expected = "a range that its field can't have";
    with("range-of-pair", &pair, range((1, 9), 1), expected);
    let one = [vec![ty::u8()]];
    with("range-backwards", &one, range((9, 1), 1), expected);
    with("range-outside", &one, range((256, 300), 1), expected);
    with("range-aligned", &one, range((1, 9), 2), expected);
    let boolean = [vec![ty::boolean()]];
    with("range-of-bool", &boolean, range((1, 9), 1), expected);
}

/// This must be refused before any thread starts. To start as many as the system allows can crash the computer.
#[test]
fn more_threads_than_are_allowed() {
    let folder = support::folder("refused-threads");
    let file = &support::write_files(&folder, &[healthy().file()])[0];
    let output = folder.join("ir");
    std::fs::create_dir(&output).unwrap();
    std::fs::write(output.join("old.000.ll"), "from an earlier program").unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_translate"));
    command.args(["ir", "--threads", "257", "app"]);
    let result = command.arg(&output).arg(file).output().unwrap();
    let said = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{said}");
    let expected = "error: 257 threads are asked for, but no more than 256 can be\n";
    assert_eq!(said, expected);
    assert!(files_in(&output).is_empty());
}

#[test]
fn a_wrong_command_line() {
    let run = |arguments: &[&OsStr]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_translate"));
        let output = command.args(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let said = run(&["dump".as_ref(), "app".as_ref()]);
    assert!(said.starts_with("usage: translate ir "), "{said}");
    let name = OsStr::from_bytes(b"app\xff");
    let said = run(&["ir".as_ref(), name, "/nowhere".as_ref(), name]);
    assert_eq!(said, "error: the name of the crate isn't UTF-8\n");
    let said = run(&[name]);
    assert!(said.starts_with("usage: "), "{said}");
    for count in ["0", "-1", "many", ""] {
        let said = run(&["ir", "--threads", count, "app", "/nowhere", "file"].map(OsStr::new));
        assert_eq!(said, "error: `--threads` needs a number that isn't 0\n");
    }
    for entry in ["printf", "printf=", "printf=one", "printf=-1", "1"] {
        let said = run(&["ir", "--variadic", entry, "app", "/nowhere", "file"].map(OsStr::new));
        assert_eq!(said, "error: `--variadic` needs a name, `=` and a number\n");
    }
    let twice = [
        "ir",
        "--variadic",
        "f=1",
        "--threads",
        "2",
        "--variadic",
        "f=1",
        "app",
    ];
    let said = run(&twice.map(OsStr::new));
    assert_eq!(said, "error: `--variadic` is given twice for one name\n");
}
