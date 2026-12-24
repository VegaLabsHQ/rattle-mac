//! Sums and differences that are checked for overflow, whose statements `src/folds.rs` knows. What is right comes from Rust's
//! `overflowing_add` and `overflowing_sub`.

mod reference;
mod support;

use reference::{lane, set_lane};
use std::path::{Path, PathBuf};
use std::process::Command;
use support::batch::{Batch, Record};
use support::bodies::Function;
use support::build::{Builder, crate_with_harness};
use support::encode::{
    Code, SATURATING, STRICT, WRAPPING, binary, constant, copy, function, import, place, rvalue,
    statement, ty, unaligned, unary, unit, wide_constant,
};
use support::shapes::{BOOL, I32, I64, INTEGERS, Scalar, U32, U64, pairs};
use support::{Clang, apple_clang, folder, llvm_clang, modules, objects, text_of};

/// The locals of a checked operation. No kind of operation has all of them.
#[derive(Clone, Copy)]
struct Locals {
    result: u32,
    test: u32,
    back: u32,
    sign: u32,
    room: u32,
}

impl Locals {
    fn new(it: &mut Builder, of: Scalar) -> Self {
        Locals {
            result: it.variable((of.ty)()),
            test: it.variable(ty::boolean()),
            back: it.variable(ty::boolean()),
            sign: it.variable(ty::boolean()),
            room: it.variable((of.ty)()),
        }
    }

    /// What the test is made of, with the types.
    fn parts(self, of: Scalar, is_sum: bool) -> Vec<(u32, Scalar)> {
        match (of.is_signed, is_sum) {
            (true, _) => vec![(self.back, BOOL), (self.sign, BOOL)],
            (false, true) => vec![(self.room, of)],
            (false, false) => vec![],
        }
    }
}

fn assign(local: u32, value: Code) -> Code {
    statement::assign(local, rvalue::operand(value))
}

/// `a + b` or `a - b`.
fn operation(of: Scalar, is_sum: bool, mode: u8, a: Code, b: Code) -> Code {
    let op = if is_sum { binary::add } else { binary::sub };
    rvalue::binary(op(mode), (of.ty)(), a, b)
}

/// The statements of a checked operation, as `compiler/elaborate/src/emit/arithmetic.rt` writes them. These are run if it
/// overflows.
fn official(
    of: Scalar,
    is_sum: bool,
    [a, b]: [Code; 2],
    own: Locals,
    on_overflow: &[Code],
) -> Vec<Code> {
    let compare = |op: Code, a: Code, b: Code| rvalue::binary(op, (of.ty)(), a, b);
    let check = statement::cond(copy(own.test), on_overflow, &[]);
    let result = |mode| {
        let value = operation(of, is_sum, mode, a.clone(), b.clone());
        statement::assign(own.result, value)
    };
    if of.is_signed {
        let way = if is_sum {
            binary::less()
        } else {
            binary::greater()
        };
        let differ = binary::not_equal();
        let differ = rvalue::binary(differ, ty::boolean(), copy(own.back), copy(own.sign));
        return vec![
            result(WRAPPING),
            statement::assign(own.back, compare(way, copy(own.result), a.clone())),
            statement::assign(
                own.sign,
                compare(binary::less(), b.clone(), constant((of.ty)(), 0)),
            ),
            statement::assign(own.test, differ),
            check,
        ];
    }
    if is_sum {
        let room = rvalue::unary(unary::not(), (of.ty)(), b.clone());
        let is_over = compare(binary::greater(), a.clone(), copy(own.room));
        return vec![
            statement::assign(own.room, room),
            statement::assign(own.test, is_over),
            check,
            result(STRICT),
        ];
    }
    let is_over = compare(binary::less(), a.clone(), b.clone());
    vec![statement::assign(own.test, is_over), check, result(STRICT)]
}

/// What Rust gives for an operation, and whether that overflows. Then whether the result went back: a sum is less than `a`
/// then, and a difference more.
fn overflowing(of: Scalar, is_sum: bool, a: u128, b: u128) -> (u128, bool, bool) {
    macro_rules! by_type {
        ($($ty:ident)+) => {
            match of.name {
                $(stringify!($ty) => {
                    let (a, b) = (a as $ty, b as $ty);
                    if is_sum {
                        let (value, overflows) = a.overflowing_add(b);
                        (value as u128, overflows, value < a)
                    } else {
                        let (value, overflows) = a.overflowing_sub(b);
                        (value as u128, overflows, value > a)
                    }
                })+
                other => unreachable!("{other} is no integer"),
            }
        };
    }
    by_type!(u8 u16 u32 u64 u128 i8 i16 i32 i64 i128)
}

/// What the operands of an operation are.
#[derive(Clone, Copy)]
enum Operands {
    Both,
    /// The first in the place of the second too
    Same,
    /// This number in the place of the first
    Left(u128),
    /// This number in the place of the second
    Right(u128),
}

/// How the statements of an operation are.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Official,
    /// With another statement before the test, so that nothing knows what these are
    Apart,
    /// With the result in the place of the first operand, as in `a += b`
    InPlace,
}

/// Adds an operation on each of many operands, which gives its result, whether it overflows, and what the test is made of.
fn add_operation(batch: &mut Batch, of: Scalar, is_sum: bool, which: Operands, form: Form) {
    let mut record = Record::new();
    let [a, b] = [0; 2].map(|_| record.operand((of.ty)(), of.size()));
    let number = |bits: u128| match u64::try_from(bits) {
        Ok(bits) => constant((of.ty)(), bits),
        Err(_) => wide_constant((of.ty)(), bits),
    };
    let (kind, mut operands) = match which {
        Operands::Both => ("both".to_string(), [a, b]),
        Operands::Same => ("same".to_string(), [a.clone(), a]),
        Operands::Left(bits) => (format!("{bits:#x} first"), [number(bits), b]),
        Operands::Right(bits) => (format!("{bits:#x} second"), [a, number(bits)]),
    };

    let own = Locals::new(&mut record.it, of);
    if form == Form::InPlace {
        let first = std::mem::replace(&mut operands[0], copy(own.result));
        record.it.add(assign(own.result, first));
    }
    let mut store = |local: u32, of: Scalar| {
        let at = place(record.result_at(of.size()), (of.ty)(), &[unaligned()]);
        statement::store(at, copy(local))
    };
    let result = store(own.result, of);
    let mut seen = vec![store(own.test, BOOL)];
    let parts = own.parts(of, is_sum);
    seen.extend(parts.into_iter().map(|(local, of)| store(local, of)));

    // An unsigned operation that overflows has no result. What is assigned here is no part of the operation.
    let other = assign(
        record.it.variable(ty::boolean()),
        constant(ty::boolean(), 0),
    );
    let mut on_overflow = seen.clone();
    on_overflow.push(other.clone());
    on_overflow.extend(of.is_signed.then(|| result.clone()));
    on_overflow.push(statement::give(unit()));
    let mut all = official(of, is_sum, operands, own, &on_overflow);
    if form == Form::Apart {
        all.insert(if of.is_signed { 3 } else { 1 }, other);
    }
    for statement in all.into_iter().chain(seen).chain([result]) {
        record.it.add(statement);
    }

    let (chosen, fill) = pairs(of.width, 1);
    let expect = move |given: &[u8], results: &mut [u8]| {
        let [a, b] = [0, 1].map(|number| lane(given, of.width, number));
        let (a, b) = match which {
            Operands::Both => (a, b),
            Operands::Same => (a, a),
            Operands::Left(bits) => (bits, b),
            Operands::Right(bits) => (a, bits),
        };
        let (value, overflows, is_back) = overflowing(of, is_sum, a, b);
        let (result, rest) = results.split_at_mut(of.size());
        let has_result = of.is_signed || !overflows;
        set_lane(result, of.width, 0, if has_result { value } else { 0 });
        rest[0] = u8::from(overflows);
        if of.is_signed {
            rest[1] = u8::from(is_back);
            rest[2] = u8::from(b > of.most());
        } else if is_sum {
            set_lane(&mut rest[1..], of.width, 0, !b);
        }
    };
    let name = if is_sum { "sum" } else { "difference" };
    let form = match form {
        Form::Official => "",
        Form::Apart => ", apart",
        Form::InPlace => ", in place",
    };
    let name = format!("{name} of {}, {kind}{form}", of.name);
    batch.add(name, record, chosen, fill, Box::new(expect));
}

#[test]
fn every_checked_operation_gives_what_rust_gives() {
    let mut batch = Batch::new();
    for of in INTEGERS {
        let all = u128::MAX >> (128 - of.width);
        for is_sum in [true, false] {
            let mut add = |which, form| add_operation(&mut batch, of, is_sum, which, form);
            add(Operands::Both, Form::Official);
            add(Operands::Both, Form::Apart);
            add(Operands::Same, Form::Official);
            // A signed one has its result before the test, so it goes to a local of its own first.
            if !of.is_signed {
                add(Operands::Both, Form::InPlace);
            }
            // The last two are the least signed number and -1, if there are signs.
            for bits in [0, 1, all >> 1, (all >> 1) + 1, all] {
                add(Operands::Left(bits), Form::Official);
                add(Operands::Right(bits), Form::Official);
            }
        }
    }
    batch.check("folds");
}

// ---- Which statements are folded

/// The locals of a function that `operating` makes. The first two are its parameters.
const A: u32 = 0;
const B: u32 = 1;
const OWN: Locals = Locals {
    result: 2,
    test: 3,
    back: 4,
    sign: 5,
    room: 6,
};
/// What the call after an overflow gives, which is nothing
const NOTHING: u32 = 7;
/// A number that has a sign if the others have none, and none if they do
const OTHER: u32 = 8;
/// A number of the same type as the others
const OTHER_RESULT: u32 = 9;

/// What the official compiler does if an operation overflows: it calls a function that doesn't come back.
fn failure() -> [Code; 2] {
    // `report` stands for that function.
    let call = function(import("report"), &[]);
    [
        statement::call(NOTHING, call, &[constant(ty::u64(), 0)]),
        statement::unreachable(),
    ]
}

/// A function that takes two numbers and gives what these statements make of them.
fn operating(of: Scalar, statements: Vec<Code>) -> Function {
    let mut it = Builder::new(&[(of.ty)(), (of.ty)()], (of.ty)());
    let own = Locals::new(&mut it, of);
    assert_eq!((own.result, own.room), (OWN.result, OWN.room));
    assert_eq!(it.variable(ty::unit()), NOTHING);
    let is_other = |it: &&Scalar| it.width == of.width && it.is_signed != of.is_signed;
    let other = INTEGERS.iter().find(is_other).unwrap();
    assert_eq!(it.variable((other.ty)()), OTHER);
    assert_eq!(it.variable((of.ty)()), OTHER_RESULT);
    for statement in statements {
        it.add(statement);
    }
    it.give(copy(OWN.result))
}

/// The modules of a program that has these functions, all of which take two numbers of this type.
fn program(name: &str, functions: Vec<(String, Scalar, Function)>) -> Vec<PathBuf> {
    let mut own = crate_with_harness("folds");
    let mut main = Builder::new(&[], ty::u8());
    for (name, of, it) in functions {
        let id = own.function(&name, it);
        let number = constant((of.ty)(), 3);
        main.call((of.ty)(), function(id, &[]), &[number.clone(), number]);
    }
    own.function("main", main.done());
    modules(name, "folds", &[own.file()])
}

/// The IR of a function.
fn body_of<'a>(text: &'a str, name: &str) -> &'a str {
    let own = format!("folds::{name}\"(");
    let mut definitions = text.split("\ndefine ").skip(1);
    let found = definitions.find(|it| it.lines().next().unwrap().contains(&own));
    let body = found.unwrap_or_else(|| panic!("nothing defines {name}"));
    body.split("\n}").next().unwrap()
}

/// A change to the official statements.
type Change = (&'static str, fn(&mut Vec<Code>));

/// Assigns whether a comparison holds, or what an operator makes of two truths.
fn assign_compared(local: u32, op: Code, of: Code, a: Code, b: Code) -> Code {
    statement::assign(local, rvalue::binary(op, of, a, b))
}

/// Puts one of the statements into a block of its own.
fn enclose(all: &mut [Code], index: usize) {
    all[index] = statement::block(&all[index..=index]);
}

/// What keeps a signed sum from being folded. Its statements give the result, whether that went back, whether `b` is
/// negative, and the test. Then comes the check.
const CHANGES_OF_SIGNED: &[Change] = &[
    ("result_again", |all| {
        all.insert(1, assign(OWN.result, copy(B)))
    }),
    ("back_again", |all| {
        all.insert(2, assign(OWN.back, copy(OWN.test)))
    }),
    ("sign_again", |all| {
        all.insert(3, assign(OWN.sign, copy(OWN.back)))
    }),
    ("a_changes", |all| all.insert(1, assign(A, copy(B)))),
    ("b_changes", |all| all.insert(2, assign(B, copy(A)))),
    ("operation_enclosed", |all| enclose(all, 0)),
    ("comparison_enclosed", |all| enclose(all, 1)),
    ("sign_enclosed", |all| enclose(all, 2)),
    ("test_enclosed", |all| enclose(all, 3)),
    ("saturating", |all| {
        let value = operation(I32, true, SATURATING, copy(A), copy(B));
        all[0] = statement::assign(OWN.result, value);
    }),
    ("difference_that_is_less", |all| {
        let value = operation(I32, false, WRAPPING, copy(A), copy(B));
        all[0] = statement::assign(OWN.result, value);
    }),
    ("another_result", |all| {
        all[1] = assign_compared(OWN.back, binary::less(), ty::i32(), copy(B), copy(A));
    }),
    ("compared_with_b", |all| {
        let result = copy(OWN.result);
        all[1] = assign_compared(OWN.back, binary::less(), ty::i32(), result, copy(B));
    }),
    ("more_than_a", |all| {
        let result = copy(OWN.result);
        all[1] = assign_compared(OWN.back, binary::greater(), ty::i32(), result, copy(A));
    }),
    ("b_is_zero", |all| {
        let zero = constant(ty::i32(), 0);
        all[2] = assign_compared(OWN.sign, binary::equal(), ty::i32(), copy(B), zero);
    }),
    ("sign_of_a", |all| {
        let zero = constant(ty::i32(), 0);
        all[2] = assign_compared(OWN.sign, binary::less(), ty::i32(), copy(A), zero);
    }),
    ("less_than_one", |all| {
        let one = constant(ty::i32(), 1);
        all[2] = assign_compared(OWN.sign, binary::less(), ty::i32(), copy(B), one);
    }),
    ("test_of_equality", |all| {
        let [back, sign] = [OWN.back, OWN.sign].map(copy);
        all[3] = assign_compared(OWN.test, binary::equal(), ty::boolean(), back, sign);
    }),
    ("test_of_the_comparison", |all| {
        let [back, other] = [OWN.back; 2].map(copy);
        all[3] = assign_compared(OWN.test, binary::not_equal(), ty::boolean(), back, other);
    }),
    ("test_of_the_sign", |all| {
        let [sign, other] = [OWN.sign; 2].map(copy);
        all[3] = assign_compared(OWN.test, binary::not_equal(), ty::boolean(), sign, other);
    }),
];

/// What keeps a signed difference from being folded. Its statements are those of a sum, with others of the first two.
const CHANGES_OF_DIFFERENCE: &[Change] = &[
    ("saturating_difference", |all| {
        let value = operation(I32, false, SATURATING, copy(A), copy(B));
        all[0] = statement::assign(OWN.result, value);
    }),
    ("sum_that_is_more", |all| {
        let value = operation(I32, true, WRAPPING, copy(A), copy(B));
        all[0] = statement::assign(OWN.result, value);
    }),
    ("difference_with_result_again", |all| {
        all.insert(1, assign(OWN.result, copy(B)))
    }),
];

/// What keeps an unsigned sum from being folded. Its statements give the room, the test, the check and the result.
const CHANGES_OF_UNSIGNED: &[Change] = &[
    ("room_again", |all| all.insert(1, assign(OWN.room, copy(A)))),
    ("test_again", |all| {
        all.insert(2, assign(OWN.test, constant(ty::boolean(), 0)))
    }),
    ("a_changes", |all| all.insert(1, assign(A, copy(B)))),
    ("b_changes", |all| all.insert(1, assign(B, copy(A)))),
    ("a_changes_after_the_check", |all| {
        all.insert(3, assign(A, copy(B)))
    }),
    ("b_changes_after_the_check", |all| {
        all.insert(3, assign(B, copy(A)))
    }),
    ("a_changes_in_the_check", |all| {
        all[2] = statement::cond(copy(OWN.test), &failure(), &[assign(A, copy(B))]);
    }),
    ("goes_on_after_an_overflow", |all| {
        all[2] = statement::cond(copy(OWN.test), &[assign(A, copy(B))], &[]);
    }),
    ("check_of_another_test", |all| {
        all[2] = statement::cond(copy(OWN.back), &failure(), &[]);
    }),
    ("room_enclosed", |all| enclose(all, 0)),
    ("test_enclosed", |all| enclose(all, 1)),
    ("check_enclosed", |all| enclose(all, 2)),
    ("result_enclosed", |all| enclose(all, 3)),
    ("less_than_the_room", |all| {
        all[1] = assign_compared(OWN.test, binary::less(), ty::u32(), copy(A), copy(OWN.room));
    }),
    ("more_than_another", |all| {
        all[1] = assign_compared(OWN.test, binary::greater(), ty::u32(), copy(A), copy(B));
    }),
    ("difference_after_the_check", |all| {
        let value = operation(U32, false, STRICT, copy(A), copy(B));
        all[3] = statement::assign(OWN.result, value);
    }),
    ("negative_b", |all| {
        let negative = rvalue::unary(unary::neg(), ty::u32(), copy(B));
        all[0] = statement::assign(OWN.room, negative);
    }),
    ("sum_of_a", |all| {
        let value = operation(U32, true, STRICT, copy(A), copy(A));
        all[3] = statement::assign(OWN.result, value);
    }),
    ("sum_of_b", |all| {
        let value = operation(U32, true, STRICT, copy(B), copy(B));
        all[3] = statement::assign(OWN.result, value);
    }),
];

/// Checked operations by their names, with how many of them are folded.
fn operations() -> Vec<(String, Scalar, Vec<Code>, usize)> {
    let mut out = Vec::new();
    let both = || [A, B].map(copy);
    let mut add = |name: &str, of: Scalar, statements: Vec<Code>, count: usize| {
        out.push((format!("{name}_{}", of.name), of, statements, count));
    };
    for of in INTEGERS {
        let three = constant((of.ty)(), 3);
        for (name, is_sum) in [("sum", true), ("difference", false)] {
            let with = |operands| official(of, is_sum, operands, OWN, &failure());
            let has_flag = usize::from(of.is_signed);
            add(name, of, with(both()), usize::from(of.is_signed || is_sum));
            add(
                &format!("{name}_with_3"),
                of,
                with([copy(A), three.clone()]),
                has_flag,
            );
            add(
                &format!("{name}_of_3"),
                of,
                with([three.clone(), copy(B)]),
                has_flag,
            );
        }
    }
    for (of, is_sum, changes) in [
        (I32, true, CHANGES_OF_SIGNED),
        (I32, false, CHANGES_OF_DIFFERENCE),
        (U32, true, CHANGES_OF_UNSIGNED),
    ] {
        for (name, change) in changes {
            let mut statements = official(of, is_sum, both(), OWN, &failure());
            change(&mut statements);
            add(name, of, statements, 0);
        }
    }
    // Whatever a check does that doesn't go on after it. The last has another checked sum in it.
    let [call, end] = failure();
    let inner = Locals {
        result: OTHER_RESULT,
        ..OWN
    };
    let checks = [
        ("assigns", vec![assign(OWN.back, copy(OWN.sign)), call, end]),
        ("gives", vec![statement::give(copy(A))]),
        ("aborts", vec![statement::abort(0)]),
        ("exits", vec![statement::exit(0)]),
        ("sums", {
            let mut own = official(U32, true, [B, A].map(copy), inner, &failure());
            own.push(statement::unreachable());
            own
        }),
    ];
    for (name, check) in checks {
        let statements = official(U32, true, both(), OWN, &check);
        let count = if name == "sums" { 2 } else { 1 };
        add(
            &format!("check_that_{name}"),
            U32,
            vec![statement::block(&statements)],
            count,
        );
    }
    // One local for two things, of which only the later one is read after it is there.
    let shared = [
        ("sum_to_a", U32, Locals { result: A, ..OWN }),
        ("sum_to_b", U32, Locals { result: B, ..OWN }),
        (
            "test_is_back",
            I32,
            Locals {
                test: OWN.back,
                ..OWN
            },
        ),
        (
            "test_is_sign",
            I32,
            Locals {
                test: OWN.sign,
                ..OWN
            },
        ),
    ];
    for (name, of, own) in shared {
        add(name, of, official(of, true, both(), own, &failure()), 1);
    }
    // One local for two things, of which the later one is there when the earlier one is read.
    let shared = [
        ("result_is_a", I32, Locals { result: A, ..OWN }),
        ("result_is_b", I32, Locals { result: B, ..OWN }),
        (
            "parts_are_one",
            I32,
            Locals {
                sign: OWN.back,
                ..OWN
            },
        ),
        ("room_is_a", U32, Locals { room: A, ..OWN }),
        ("room_is_b", U32, Locals { room: B, ..OWN }),
    ];
    for (name, of, own) in shared {
        add(name, of, official(of, true, both(), own, &failure()), 0);
    }
    // The statements for numbers with a sign, on those that have none, and the other way around.
    for of in [U32, I32] {
        let other = Scalar {
            is_signed: !of.is_signed,
            ..of
        };
        add(
            "other_statements",
            of,
            official(other, true, both(), OWN, &failure()),
            0,
        );
    }
    let two_types = [A, OTHER].map(copy);
    add(
        "operands_of_two_types",
        I32,
        official(I32, true, two_types, OWN, &failure()),
        0,
    );
    out
}

/// Only the statements of the official compiler are folded. If one of them is another, if a local changes in between or if
/// they are not in one block, all are translated one by one.
#[test]
fn refused() {
    let all = operations();
    let functions = all
        .iter()
        .map(|(name, of, statements, _)| (name.clone(), *of, operating(*of, statements.clone())));
    let text = text_of(&program("folds-refused", functions.collect()));
    for (name, of, _, count) in &all {
        let body = body_of(&text, name);
        let folds = body.matches(".with.overflow.").count();
        assert_eq!(folds, *count, "in {name}");
        // The sum after the check is the one that was tested, and isn't computed again.
        let is_again = !of.is_signed && *count > 0 && body.contains(" = add ");
        assert!(!is_again, "{name} has:{body}");
    }
}

/// The instructions that a function starts with, up to the first `ret`, of the machine code in these files.
fn start_of(code: &str, name: &str) -> Vec<String> {
    let own = format!("folds::{name}>:");
    let mut lines = code
        .lines()
        .skip_while(|line| !line.ends_with(&own))
        .skip(1);
    let mut out = Vec::new();
    while out.last().is_none_or(|last| last != "ret") {
        let line = lines.next().unwrap_or_else(|| panic!("{name} has no end"));
        out.push(line.split_whitespace().next().unwrap_or("ret").to_string());
    }
    out
}

/// A checked operation is one instruction that sets the flags, and one branch.
#[test]
fn assembly() {
    let mut functions = Vec::new();
    let mut expected = Vec::new();
    for of in [I32, I64, U32, U64] {
        for (name, is_sum) in [("sum", true), ("difference", false)] {
            let name = format!("{name}_{}", of.name);
            let statements = official(of, is_sum, [A, B].map(copy), OWN, &failure());
            functions.push((name.clone(), of, operating(of, statements)));
            let branch = match (of.is_signed, is_sum) {
                (true, _) => "b.vs",
                (false, true) => "b.hs",
                (false, false) => "b.lo",
            };
            expected.push((name, [if is_sum { "adds" } else { "subs" }, branch, "ret"]));
        }
    }
    let modules = program("folds-assembly", functions);
    let folder = folder("folds-objects");
    let objdump = Path::new(llvm_clang().get_program()).with_file_name("llvm-objdump");
    for (compiler, clang) in [("apple", apple_clang as Clang), ("llvm", llvm_clang)] {
        for level in ["-O1", "-O3"] {
            let way = format!("{compiler}{level}");
            let objects = objects(&folder.join(&way), &modules, clang, level);
            let output = Command::new(&objdump)
                .args(["-d", "--no-show-raw-insn", "--no-leading-addr"])
                .args(objects)
                .output();
            let code = String::from_utf8(output.unwrap().stdout).unwrap();
            for (name, expected) in &expected {
                assert_eq!(start_of(&code, name), expected, "{name} by {way}");
            }
        }
    }
}
