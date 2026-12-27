//! Programs that run. What each case reports is worked out by hand from the official semantics.

use super::bodies::{Crate, Crossing, Function, Impl, Repr};
use super::build::{Builder, choosing, crate_with_harness};
use super::encode::{
    ACQUIRE_RELEASE, ANY_NAN, BINARY32, BINARY64, COMPARE_BYTES, COPY_BYTES, COPY_NONOVERLAPPING,
    Code, FILL_BYTES, SATURATING, SEQ_CST, STRICT, WRAPPING, binary, constant, copy, element,
    field, from_table, function, further, id, impl_constant, import, indirect, initial, intrinsic,
    known, method, place, rvalue, statement, table_part, term, ty, unary, unit, vector,
    wide_constant,
};

/// Something that the program can do, and the line that the harness then writes.
pub struct Case {
    pub name: &'static str,
    /// How the harness runs it.
    pub how: &'static str,
    pub expected: &'static str,
}

/// A program whose `main` runs the case that the harness chooses.
pub struct Cases {
    pub own: Crate,
    functions: Vec<u64>,
    pub all: Vec<Case>,
}

impl Cases {
    /// Adds a case that is this function, which gives an exit code.
    fn add(&mut self, name: &'static str, expected: &'static str, function: Function) {
        self.add_run(name, "", expected, function);
    }

    fn add_run(
        &mut self,
        name: &'static str,
        how: &'static str,
        expected: &'static str,
        it: Function,
    ) {
        self.functions.push(self.own.function(name, it));
        self.all.push(Case {
            name,
            how,
            expected,
        });
    }
}

fn case() -> Builder {
    Builder::new(&[], ty::u8())
}

fn u64_of(n: u64) -> Code {
    constant(ty::u64(), n)
}

/// Adds a generic struct with just a field of its parameter's type, and gives the type that `depth` of these
/// make of the type `T`, each around the one before.
fn wrapped(it: &mut Builder, wrapper: u64, innermost: Code, depth: u32) -> Code {
    let mut last = it.term(term::of(innermost));
    for _ in 0..depth {
        last = it.term(term::named(wrapper, &[last]));
    }
    ty::term(last)
}

fn limits(cases: &mut Cases) {
    let wrapper = cases.own.structure("Wrapper", 1, &[], &[ty::term(0)]);
    // A scalar in 128 structs is as deep as a type can be. This also makes such a value, and takes it apart.
    let mut it = case();
    let outermost = wrapped(&mut it, wrapper, ty::u32(), 128);
    let size = it.set(ty::u64(), rvalue::size_of(outermost));
    it.report(size);
    let mut value = constant(ty::u32(), 77);
    for level in 1..=128 {
        value = it.set(
            ty::term(level),
            rvalue::construct(ty::term(level), 0, &[value]),
        );
    }
    for level in (0..128).rev() {
        value = it.set(ty::term(level), rvalue::extract(value, 0, 0));
    }
    it.report_as(ty::u32(), value);
    cases.add("limits_by_value_128", " 4 77 exit 0", it.done());

    let mut it = case();
    let outermost = wrapped(&mut it, wrapper, ty::u32(), 129);
    it.report(u64_of(1));
    let size = it.set(ty::u64(), rvalue::size_of(outermost));
    it.report(size);
    cases.add("limits_by_value_129", " 1 exit 203", it.done());

    // The function itself can't be entered if a variable of its has no layout.
    let mut it = case();
    let outermost = wrapped(&mut it, wrapper, ty::u32(), 129);
    it.report(u64_of(1));
    it.variable(outermost);
    cases.add("limits_variable_129", " exit 203", it.done());

    let pointer = cases.own.structure("Pointer", 1, &[], &[ty::non_null()]);
    let mut it = case();
    let outermost = wrapped(&mut it, pointer, ty::u32(), 200);
    let size = it.set(ty::u64(), rvalue::size_of(outermost));
    it.report(size);
    cases.add("limits_behind_pointers_200", " 8 exit 0", it.done());

    let sizes = [
        ("limits_size_2_50", 1 << 50, " 0 1125899906842624 exit 0"),
        (
            "limits_size_most",
            (1 << 63) - 1,
            " 0 9223372036854775807 exit 0",
        ),
        ("limits_size_2_63", 1 << 63, " 0 exit 203"),
        ("limits_size_all", u64::MAX, " 0 exit 203"),
    ];
    for (name, count, expected) in sizes {
        let mut it = case();
        let array = it.ty(term::array(ty::u8(), count));
        it.report(u64_of(0));
        let size = it.set(ty::u64(), rvalue::size_of(array));
        it.report(size);
        cases.add(name, expected, it.done());
    }
    // The sizes of these fields add up to more than a `u64` has.
    let fields = [ty::term(0), ty::term(0), ty::term(0)];
    let sum = cases
        .own
        .structure("Sum", 0, &[term::array(ty::u8(), (1 << 63) - 1)], &fields);
    let product = cases.own.structure(
        "Product",
        0,
        &[term::array(ty::u64(), 1 << 62)],
        &[ty::term(0)],
    );
    for (name, ty) in [("limits_size_sum", sum), ("limits_size_product", product)] {
        let mut it = case();
        let own = it.ty(term::named(ty, &[]));
        let size = it.set(ty::u64(), rvalue::size_of(own));
        it.report(size);
        cases.add(name, " exit 203", it.done());
    }

    // Generic arguments may nest 300 deep. It is a limit of this translator's own, for functions that call
    // themselves with ever larger types. As with any term that has no value, a function that has a larger one
    // can't be entered (`can_enter` in `Denotation.antt`).
    for (name, depth, expected) in [
        ("limits_arguments_300", 300, " 1 8 exit 0"),
        ("limits_arguments_301", 301, " exit 203"),
    ] {
        let mut it = case();
        let outermost = wrapped(&mut it, pointer, ty::u32(), depth);
        it.report(u64_of(1));
        let size = it.set(ty::u64(), rvalue::size_of(outermost));
        it.report(size);
        cases.add(name, expected, it.done());
    }
    let grow = id("cases::grow");
    let mut it = Builder::new(&[], ty::unit());
    it.function.generics = 1;
    let larger = it.term(term::named(pointer, &[0]));
    it.call(ty::unit(), function(grow, &[known(larger)]), &[]);
    cases.own.function("grow", it.give(unit()));
    let mut it = case();
    let smallest = it.term(term::of(ty::u32()));
    it.report(u64_of(1));
    it.call(ty::unit(), function(grow, &[known(smallest)]), &[]);
    cases.add("limits_endless", " 1 exit 203", it.done());

    // An impl whose part is another's, and so on. A chain of 128 impls is the longest.
    let trait_id = id("cases::Chain");
    let terms = vec![term::of(ty::u32())];
    let end = Impl {
        trait_id,
        terms,
        parts: vec![0],
        ..Impl::default()
    };
    let end = cases.own.implement("chain_end", end);
    let link = Impl {
        trait_id,
        generics: 1,
        terms: vec![term::part(0, 0)],
        parts: vec![1],
        ..Impl::default()
    };
    let link = cases.own.implement("chain_link", link);
    let chains = [
        ("limits_chain_128", 128, " 4 exit 0"),
        ("limits_chain_129", 129, " exit 203"),
    ];
    for (name, impls, expected) in chains {
        let mut it = case();
        let mut witness = it.term(term::witness(end, &[]));
        for _ in 1..impls {
            witness = it.term(term::witness(link, &[witness]));
        }
        let part = it.ty(term::part(witness, 0));
        let size = it.set(ty::u64(), rvalue::size_of(part));
        it.report(size);
        cases.add(name, expected, it.done());
    }

    // No stack has room for this frame.
    let mut it = case();
    let array = it.ty(term::array(ty::u8(), 1 << 30));
    let zeros = it.set(
        array.clone(),
        rvalue::intrinsic(intrinsic::repeat(array), &[constant(ty::u8(), 0)]),
    );
    let first = it.set(ty::u8(), rvalue::extract(zeros, 0, 0));
    it.report_as(ty::u8(), first);
    cases.add("limits_frame", " exit 201", it.done());

    // A step that LLVM can't have as the size of an element.
    let mut it = case();
    let array = it.ty(term::array(ty::u8(), 1 << 61));
    let one = it.set(
        ty::u64(),
        rvalue::intrinsic(intrinsic::black_box(ty::u64()), &[u64_of(1)]),
    );
    let null = constant(ty::raw(), 0);
    let after = it.set(
        ty::raw(),
        rvalue::address_of(place(null.clone(), array, &[further(one)])),
    );
    let distance = it.set(
        ty::isize(),
        rvalue::intrinsic(intrinsic::distance(), &[after, null]),
    );
    it.report_as(ty::i64(), distance);
    cases.add("limits_step", " 2305843009213693952 exit 0", it.done());
}

fn arithmetic(cases: &mut Cases) {
    let mut it = case();
    let calculate = |it: &mut Builder, op: Code, ty: fn() -> Code, a: u64, b: u64| {
        let r = it.set(
            ty(),
            rvalue::binary(op, ty(), constant(ty(), a), constant(ty(), b)),
        );
        it.report_as(ty(), r);
    };
    const MIN: u64 = 1 << 31;
    const MINUS_ONE: u64 = 0xffff_ffff;
    calculate(&mut it, binary::add(WRAPPING), ty::u8, 250, 10); // 4
    calculate(&mut it, binary::add(SATURATING), ty::u8, 250, 10); // 255
    calculate(&mut it, binary::sub(WRAPPING), ty::u16, 1, 2); // 65535
    calculate(&mut it, binary::mul(SATURATING), ty::u16, 300, 300); // 65535
    calculate(&mut it, binary::div(WRAPPING), ty::u32, 7, 2); // 3
    calculate(&mut it, binary::min(STRICT), ty::i8, 0xff, 1); // -1
    calculate(&mut it, binary::max(STRICT), ty::u8, 0xff, 1); // 255
    calculate(&mut it, binary::shl(WRAPPING), ty::u32, 1, 33); // 2
    calculate(
        &mut it,
        binary::shr(STRICT),
        ty::i64,
        8u64.wrapping_neg(),
        1,
    ); // -4
    calculate(&mut it, binary::rotate_left(), ty::u16, 0x8001, 1); // 3
    calculate(&mut it, binary::nand(), ty::boolean, 1, 1); // 0
    calculate(&mut it, binary::xor(), ty::u8, 6, 3); // 5
    calculate(&mut it, binary::div(SATURATING), ty::i32, MIN, MINUS_ONE); // 2147483647
    calculate(&mut it, binary::rem(WRAPPING), ty::i32, MIN, MINUS_ONE); // 0
    let expected = " 4 255 65535 65535 3 18446744073709551615 255 2 18446744073709551612 3 0 5 2147483647 0 exit 0";
    cases.add("integers", expected, it.done());

    // An address is a number with no sign.
    let mut it = case();
    for (a, b) in [(16, 8), (8, 16), (8, 8), (1 << 63, 1)] {
        let hidden =
            |n: u64| rvalue::intrinsic(intrinsic::black_box(ty::raw()), &[constant(ty::raw(), n)]);
        let (a, b) = (it.set(ty::raw(), hidden(a)), it.set(ty::raw(), hidden(b)));
        let order = rvalue::binary(binary::three_way(), ty::raw(), a, b);
        let order = it.set(ty::i8(), order);
        it.report_as(ty::i8(), order);
    }
    let expected = " 1 18446744073709551615 0 1 exit 0";
    cases.add("orders_of_pointers", expected, it.done());

    let mut it = case();
    // `MIN / -1` wraps to itself.
    let (least, one) = (constant(ty::i32(), MIN), constant(ty::i32(), MINUS_ONE));
    let r = it.set(
        ty::i32(),
        rvalue::binary(binary::div(WRAPPING), ty::i32(), least, one),
    );
    let r = it.set(ty::u32(), rvalue::cast(ty::i32(), ty::u32(), r));
    it.report_as(ty::u32(), r); // 2147483648
    // The amount of a shift may have another type.
    let shifted = rvalue::binary(
        binary::shl(STRICT),
        ty::u64(),
        u64_of(3),
        constant(ty::u8(), 40),
    );
    let r = it.set(ty::u64(), shifted);
    it.report(r); // 3298534883328
    let compare = |it: &mut Builder, op: Code, result: Code, a: u64, b: u64| {
        let r = rvalue::binary(op, ty::i8(), constant(ty::i8(), a), constant(ty::i8(), b));
        let r = it.set(result.clone(), r);
        it.report_as(result, r);
    };
    compare(&mut it, binary::three_way(), ty::i8(), 0xff, 5); // -1
    compare(&mut it, binary::less(), ty::boolean(), 0xff, 5); // 1
    compare(&mut it, binary::equal(), ty::boolean(), 0xff, 5); // 0
    let of_one = |it: &mut Builder, op: Code, ty: fn() -> Code, a: u64| {
        let r = it.set(ty(), rvalue::unary(op, ty(), constant(ty(), a)));
        it.report_as(ty(), r);
    };
    of_one(&mut it, unary::leading_zeros(), ty::u32, 1); // 31
    of_one(&mut it, unary::swap_bytes(), ty::u16, 0x1234); // 13330
    of_one(&mut it, unary::neg(), ty::u8, 1); // 255
    of_one(&mut it, unary::not(), ty::boolean, 1); // 0
    // Twice the largest number is still the largest.
    let most = wide_constant(ty::u128(), u128::MAX);
    let two = constant(ty::u128(), 2);
    let r = it.set(
        ty::u128(),
        rvalue::binary(binary::mul(SATURATING), ty::u128(), most, two),
    );
    let low = it.set(ty::u64(), rvalue::truncating_cast(ty::u128(), ty::u64(), r));
    it.report(low); // 18446744073709551615
    let expected = " 2147483648 3298534883328 18446744073709551615 1 0 31 13330 255 0 18446744073709551615 exit 0";
    cases.add("more_integers", expected, it.done());

    let mut it = case();
    let float = |value: f64| constant(ty::f64(), value.to_bits());
    let cast = |it: &mut Builder, from: Code, to: Code, value: Code| {
        let r = it.set(to.clone(), rvalue::saturating_cast(from, to.clone(), value));
        it.report_as(to, r);
    };
    cast(&mut it, ty::f64(), ty::u8(), float(-1.5)); // 0
    cast(&mut it, ty::f64(), ty::u8(), float(300.7)); // 255
    cast(&mut it, ty::f64(), ty::i32(), float(f64::NAN)); // 0
    cast(
        &mut it,
        ty::i32(),
        ty::u8(),
        constant(ty::i32(), 0xffff_fffb),
    ); // 0
    cast(&mut it, ty::i32(), ty::i16(), constant(ty::i32(), 70000)); // 32767
    // A NaN on the left gives the right, and one on the right gives the left.
    let calculate = |it: &mut Builder, op: Code, a: f64, b: f64| {
        let r = rvalue::binary(
            op,
            ty::f64(),
            constant(ty::f64(), a.to_bits()),
            constant(ty::f64(), b.to_bits()),
        );
        let r = it.set(ty::f64(), r);
        cast(it, ty::f64(), ty::u64(), r);
    };
    calculate(&mut it, binary::min(STRICT), f64::NAN, 4.0); // 4
    calculate(&mut it, binary::max(STRICT), 5.0, f64::NAN); // 5
    calculate(&mut it, binary::add(STRICT), 1.5, 2.5); // 4
    let compared = rvalue::binary(
        binary::not_equal(),
        ty::f64(),
        float(f64::NAN),
        float(f64::NAN),
    );
    let r = it.set(ty::boolean(), compared);
    it.report_as(ty::boolean(), r); // 1
    cases.add("floats", " 0 255 0 0 32767 4 5 4 1 exit 0", it.done());
}

/// A NaN is never a result of choosing the larger or the smaller number, not even a signaling one. And a constant NaN has
/// the bits that it says. LLVM knows some instructions that nearly do these things.
fn nans(cases: &mut Cases) {
    const SIGNALING: u64 = 0x7ff0_0000_0000_0001;
    const WITH_BITS: u64 = 0x7ff8_0000_0000_0005;
    let hide = |it: &mut Builder, bits: u64| {
        let hidden = rvalue::intrinsic(
            intrinsic::black_box(ty::f64()),
            &[constant(ty::f64(), bits)],
        );
        it.set(ty::f64(), hidden)
    };
    let report = |it: &mut Builder, value: Code| {
        let bits = it.set(ty::u64(), rvalue::bit_cast(ty::f64(), ty::u64(), value));
        it.report(bits);
    };
    // LLVM would choose from the bits of both numbers, or from both sums, if it could.
    let report_sum = |it: &mut Builder, value: Code, other: Code| {
        let sum = rvalue::binary(binary::add(ANY_NAN), ty::f64(), value, other);
        let sum = it.set(ty::f64(), sum);
        report(it, sum);
    };

    let mut it = case();
    let one = hide(&mut it, 1f64.to_bits());
    let three = || constant(ty::f64(), 3f64.to_bits());
    // Each choice has a NaN of its own. With the same one, LLVM would compare once for several of them, and then choose
    // with another instruction.
    for op in [binary::max(ANY_NAN), binary::min(ANY_NAN)] {
        for is_first in [true, false] {
            let nan = hide(&mut it, SIGNALING);
            let (a, b) = if is_first {
                (nan, three())
            } else {
                (three(), nan)
            };
            let chosen = it.set(ty::f64(), rvalue::binary(op.clone(), ty::f64(), a, b));
            report_sum(&mut it, chosen, one.clone());
        }
    }
    // The same with a branch.
    for is_first in [true, false] {
        let nan = hide(&mut it, SIGNALING);
        let (a, b) = if is_first {
            (nan.clone(), three())
        } else {
            (three(), nan.clone())
        };
        let is_less = rvalue::binary(binary::less(), ty::f64(), a, b);
        let is_less = it.set(ty::boolean(), is_less);
        let chosen = it.variable(ty::f64());
        let take = |value: Code| [statement::assign(chosen, rvalue::operand(value))];
        it.add(statement::cond(is_less, &take(nan), &take(three())));
        report_sum(&mut it, copy(chosen), one.clone());
    }
    // 4 has these bits.
    let expected = " 4616189618054758400 4616189618054758400 4616189618054758400 4616189618054758400 \
                    4616189618054758400 4616189618054758400 exit 0";
    cases.add("signaling_nans", expected, it.done());

    let mut it = case();
    let nan = hide(&mut it, WITH_BITS);
    let root = rvalue::unary(unary::sqrt(ANY_NAN), ty::f64(), nan);
    let root = it.set(ty::f64(), root);
    let canonical = rvalue::unary(unary::canonical(), ty::f64(), root.clone());
    let canonical = it.set(ty::f64(), canonical);
    report(&mut it, canonical);
    let is_nan = rvalue::unary(unary::is_nan(), ty::f64(), root.clone());
    let is_nan = it.set(ty::boolean(), is_nan);
    let chosen = it.variable(ty::f64());
    let take = |value: Code| [statement::assign(chosen, rvalue::operand(value))];
    let usual = constant(ty::f64(), 0x7ff8_0000_0000_0000);
    it.add(statement::cond(is_nan, &take(usual), &take(root)));
    report(&mut it, copy(chosen));
    let expected = " 9221120237041090560 9221120237041090560 exit 0";
    cases.add("canonical_nans", expected, it.done());
}

/// The two types of float. Each result goes to a local of the type that the official semantics gives it.
fn floats_with_and_without_bits(cases: &mut Cases) {
    let mut it = case();
    let float = |value: f64| constant(ty::f64(), value.to_bits());
    let maybe = |it: &mut Builder, value: Code| {
        it.set(
            ty::maybe_f64(),
            rvalue::rounding_cast(STRICT, ty::f64(), ty::maybe_f64(), value),
        )
    };
    let report = |it: &mut Builder, value: Code| {
        let whole = rvalue::saturating_cast(ty::f64(), ty::u64(), value);
        let whole = it.set(ty::u64(), whole);
        it.report(whole);
    };
    let choose = |it: &mut Builder, value: Code| {
        let chosen = it.set(ty::f64(), rvalue::choose_bits(BINARY64, value));
        report(it, chosen);
    };
    let x = maybe(&mut it, float(2.25));
    choose(&mut it, x.clone()); // 2

    // If either operand is a `MaybeNan`, so is the result.
    let sum = rvalue::binary(binary::add(STRICT), ty::f64(), float(1.75), x.clone());
    let sum = it.set(ty::maybe_f64(), sum);
    choose(&mut it, sum); // 4
    let product = rvalue::binary(binary::mul(STRICT), ty::maybe_f64(), x.clone(), float(4.0));
    let nine = it.set(ty::maybe_f64(), product);
    choose(&mut it, nine.clone()); // 9
    let all = rvalue::mul_add(STRICT, ty::f64(), float(2.0), float(3.0), x.clone());
    let all = it.set(ty::maybe_f64(), all);
    choose(&mut it, all); // 6 + 2.25
    let root = rvalue::unary(unary::sqrt(STRICT), ty::maybe_f64(), nine.clone());
    let root = it.set(ty::maybe_f64(), root);
    choose(&mut it, root); // 3

    // `any_nan` chooses the bits itself.
    let less = rvalue::binary(
        binary::sub(ANY_NAN),
        ty::maybe_f64(),
        x.clone(),
        float(0.25),
    );
    let less = it.set(ty::f64(), less);
    report(&mut it, less); // 2
    let up = rvalue::unary(unary::ceil(ANY_NAN), ty::maybe_f64(), x.clone());
    let up = it.set(ty::f64(), up);
    report(&mut it, up); // 3
    let all = rvalue::mul_add(ANY_NAN, ty::maybe_f64(), nine, x.clone(), float(0.75));
    let all = it.set(ty::f64(), all);
    report(&mut it, all); // 20.25 + 0.75

    // So does `canonical`, always the same.
    let zero = maybe(&mut it, float(0.0));
    let nan = rvalue::binary(binary::div(STRICT), ty::maybe_f64(), zero.clone(), zero);
    let nan = it.set(ty::maybe_f64(), nan);
    let nan = it.set(
        ty::f64(),
        rvalue::unary(unary::canonical(), ty::maybe_f64(), nan),
    );
    let bits = it.set(ty::u64(), rvalue::bit_cast(ty::f64(), ty::u64(), nan));
    it.report(bits); // 0x7ff8000000000000

    let short = rvalue::rounding_cast(STRICT, ty::maybe_f64(), ty::maybe_f32(), x);
    let short = it.set(ty::maybe_f32(), short);
    let short = it.set(ty::f32(), rvalue::choose_bits(BINARY32, short));
    let bits = it.set(ty::u32(), rvalue::bit_cast(ty::f32(), ty::u32(), short));
    it.report_as(ty::u32(), bits); // 0x40100000
    let expected = " 2 4 9 8 3 2 3 21 9221120237041090560 1074790400 exit 0";
    cases.add("floats_with_and_without_bits", expected, it.done());
}

/// Types and values that are passed in each of the ways, and enums in each of the layouts.
fn data(cases: &mut Cases) {
    // This gives what it takes.
    let mut echo = Builder::new(&[ty::term(0)], ty::term(0));
    echo.function.generics = 1;
    // No other hint would keep the call at every level.
    echo.function.hints = [false, true, false];
    let echo = cases.own.function("echo", echo.give(copy(0)));

    let mut it = case();
    let bytes7 = it.term(term::array(ty::u8(), 7)); // One word.
    let bytes12 = it.term(term::array(ty::u8(), 12)); // Two words.
    let words5 = it.term(term::array(ty::u64(), 5)); // Its address.
    let words2 = it.term(term::array(ty::u64(), 2)); // Two numbers.
    let echoed = |it: &mut Builder, array: u32, element: Code, fields: Vec<Code>, index: u32| {
        let value = it.set(
            ty::term(array),
            rvalue::construct(ty::term(array), 0, &fields),
        );
        let value = it.call(ty::term(array), function(echo, &[known(array)]), &[value]);
        let own = it.set(element.clone(), rvalue::extract(value, 0, index));
        it.report_as(element, own);
    };
    let numbers =
        |ty: fn() -> Code, count: u64| (0..count).map(|n| constant(ty(), 100 + n)).collect();
    echoed(&mut it, bytes7, ty::u8(), numbers(ty::u8, 7), 6); // 106
    echoed(&mut it, bytes12, ty::u8(), numbers(ty::u8, 12), 11); // 111
    echoed(&mut it, words5, ty::u64(), numbers(ty::u64, 5), 4); // 104
    echoed(&mut it, words2, ty::u64(), numbers(ty::u64, 2), 1); // 101
    cases.add("passing", " 106 111 104 101 exit 0", it.done());

    // A large value is passed by its address, but what the callee does to its parameter stays there.
    let mut replace = Builder::new(&[ty::term(0)], ty::u64());
    let own = replace.ty(term::array(ty::u64(), 5));
    replace.function.hints = [false, true, false];
    let nines = rvalue::intrinsic(intrinsic::repeat(own), &[u64_of(9)]);
    replace.add(statement::assign(0, nines));
    let first = replace.set(ty::u64(), rvalue::extract(copy(0), 0, 4));
    let replace = cases.own.function("replace", replace.give(first));
    let mut it = case();
    let array = it.ty(term::array(ty::u64(), 5));
    let fives = rvalue::intrinsic(intrinsic::repeat(array.clone()), &[u64_of(5)]);
    let fives = it.set(array, fives);
    let result = it.call(
        ty::u64(),
        function(replace, &[]),
        std::slice::from_ref(&fives),
    );
    it.report(result);
    let own = it.set(ty::u64(), rvalue::extract(fives, 0, 4));
    it.report(own);
    cases.add("passing_by_value", " 9 5 exit 0", it.done());

    // The result may go to where an argument was.
    let mut reversed = Builder::new(&[ty::term(0)], ty::term(0));
    let array = reversed.ty(term::array(ty::u64(), 5));
    reversed.function.hints = [false, true, false];
    let fields: Vec<Code> = (0..5)
        .map(|index| reversed.set(ty::u64(), rvalue::extract(copy(0), 0, 4 - index)))
        .collect();
    let result = reversed.set(array.clone(), rvalue::construct(array, 0, &fields));
    let reversed = cases.own.function("reversed", reversed.give(result));
    let mut it = case();
    let array = it.ty(term::array(ty::u64(), 5));
    let value = it.variable(array.clone());
    let numbers: Vec<Code> = (0..5).map(u64_of).collect();
    it.add(statement::assign(
        value,
        rvalue::construct(array, 0, &numbers),
    ));
    it.add(statement::call(
        value,
        function(reversed, &[]),
        &[copy(value)],
    ));
    for index in 0..5 {
        let own = it.set(ty::u64(), rvalue::extract(copy(value), 0, index));
        it.report(own);
    }
    cases.add("passing_in_place", " 4 3 2 1 0 exit 0", it.done());

    let option = cases.own.ty(
        "Option",
        1,
        &[],
        &[vec![], vec![ty::term(0)]],
        Repr::default(),
    );
    let mut it = case();
    let both = |it: &mut Builder, inner: Code, value: Code| {
        let inner = it.term(term::of(inner));
        let own = it.ty(term::named(option, &[inner]));
        let size = it.set(ty::u64(), rvalue::size_of(own.clone()));
        it.report(size);
        for (variant, fields) in [(0, vec![]), (1, vec![value])] {
            let made = it.set(
                own.clone(),
                rvalue::construct(own.clone(), variant, &fields),
            );
            let variant = it.set(ty::u32(), rvalue::variant_of(made));
            it.report_as(ty::u32(), variant);
        }
        own
    };
    // These have room for the tag in what no value of the field is.
    let some = it.set(ty::non_null(), rvalue::static_pointer(id("cases::NUMBER")));
    both(&mut it, ty::non_null(), some); // 8 0 1
    let inner = both(&mut it, ty::boolean(), constant(ty::boolean(), 1)); // 1 0 1
    let some = it.set(inner.clone(), rvalue::construct(inner.clone(), 0, &[]));
    both(&mut it, inner, some); // 1 0 1
    both(&mut it, ty::u32(), constant(ty::u32(), 0)); // 8 0 1
    cases.add("options", " 8 0 1 1 0 1 1 0 1 8 0 1 exit 0", it.done());

    let repr = Repr {
        discriminants: vec![5, -7, 100],
        tag: Some(6),
        ..Repr::default()
    };
    let sparse = cases
        .own
        .ty("Sparse", 0, &[], &[vec![], vec![], vec![]], repr);
    let mut it = case();
    let own = it.ty(term::named(sparse, &[]));
    let size = it.set(ty::u64(), rvalue::size_of(own.clone()));
    it.report(size);
    for variant in 0..3 {
        let made = it.set(own.clone(), rvalue::construct(own.clone(), variant, &[]));
        let number = it.set(ty::u32(), rvalue::variant_of(made.clone()));
        it.report_as(ty::u32(), number);
    }
    cases.add("sparse_tags", " 2 0 1 2 exit 0", it.done());
}

/// What a `repr` and an attribute change.
fn layouts(cases: &mut Cases) {
    // The last field comes first in memory, then the first.
    let fields = [ty::u8(), ty::u64(), ty::u16()];
    let repr = Repr {
        orders: vec![vec![2, 0, 1]],
        ..Repr::default()
    };
    let ordered = cases.own.ty("Ordered", 0, &[], &[fields.to_vec()], repr);
    let mut it = case();
    let own = it.ty(term::named(ordered, &[]));
    let size = it.set(ty::u64(), rvalue::size_of(own.clone()));
    it.report(size);
    let null = constant(ty::raw(), 0);
    for index in 0..3 {
        let at = place(null.clone(), own.clone(), &[field(0, index)]);
        let at = it.set(ty::raw(), rvalue::address_of(at));
        let operands = [at, null.clone()];
        let by = rvalue::intrinsic(intrinsic::distance(), &operands);
        let by = it.set(ty::isize(), by);
        it.report_as(ty::i64(), by);
    }
    cases.add("layout_orders", " 16 2 8 0 exit 0", it.done());

    // The numbers from 21 up to 9 are free. A single tag is the one of both ends that is nearer to 0.
    let option = cases.own.id("Option");
    let repr = Repr {
        valid: Some((10, 20)),
        ..Repr::default()
    };
    let small = cases.own.ty("Small", 0, &[], &[vec![ty::u8()]], repr);
    let mut it = case();
    let small = it.term(term::named(small, &[]));
    let own = it.ty(term::named(option, &[small]));
    let size = it.set(ty::u64(), rvalue::size_of(own.clone()));
    it.report(size);
    let fifteen = rvalue::construct(ty::term(small), 0, &[constant(ty::u8(), 15)]);
    let fifteen = it.set(ty::term(small), fifteen);
    for (variant, fields) in [(0, vec![]), (1, vec![fifteen])] {
        let made = rvalue::construct(own.clone(), variant, &fields);
        let made = it.set(own.clone(), made);
        let number = it.set(ty::u32(), rvalue::variant_of(made.clone()));
        it.report_as(ty::u32(), number);
        let byte = intrinsic::transmute(own.clone(), ty::u8());
        let byte = it.set(ty::u8(), rvalue::intrinsic(byte, &[made]));
        it.report_as(ty::u8(), byte);
    }
    cases.add("layout_valid_range", " 1 0 9 1 15 exit 0", it.done());

    // The same type with and without its niche.
    let mut it = case();
    for (name, hides_niche) in [("Shown", false), ("Hidden", true)] {
        let repr = Repr {
            hides_niche,
            ..Repr::default()
        };
        let own = cases.own.ty(name, 0, &[], &[vec![ty::non_null()]], repr);
        let own = it.term(term::named(own, &[]));
        let own = it.ty(term::named(option, &[own]));
        let size = it.set(ty::u64(), rvalue::size_of(own));
        it.report(size);
    }
    cases.add("layout_hidden_niche", " 8 16 exit 0", it.done());
}

/// Values at the ends of what LLVM is told that they can be. Each goes through a function of its own, which only has that.
fn ends_of_ranges(cases: &mut Cases) {
    let option = cases.own.id("Option");
    let mut it = case();

    // `None` has the number after those of a `bool`.
    let mut some = Builder::new(&[ty::boolean()], ty::term(1));
    some.function.terms = vec![term::of(ty::boolean()), term::named(option, &[0])];
    some.function.hints = [false, true, false];
    let made = some.set(ty::term(1), rvalue::construct(ty::term(1), 1, &[copy(0)]));
    let some = cases.own.function("some_bool", some.give(made));
    let inner = it.term(term::of(ty::boolean()));
    let own = it.ty(term::named(option, &[inner]));
    for value in [0, 1] {
        let made = it.call(
            own.clone(),
            function(some, &[]),
            &[constant(ty::boolean(), value)],
        );
        let number = it.set(ty::u32(), rvalue::variant_of(made.clone()));
        it.report_as(ty::u32(), number);
        let inner = it.set(ty::boolean(), rvalue::extract(made, 1, 0));
        it.report_as(ty::boolean(), inner);
    }

    // The range goes on past the numbers of its field.
    let repr = Repr {
        valid: Some((5, 1000)),
        ..Repr::default()
    };
    let far = cases.own.ty("EndsFar", 0, &[], &[vec![ty::u8()]], repr);
    let mut high = Builder::new(&[ty::term(0)], ty::boolean());
    high.function.terms = vec![term::named(far, &[])];
    high.function.hints = [false, true, false];
    let number = high.set(ty::u8(), rvalue::extract(copy(0), 0, 0));
    let is_high = high.set(
        ty::boolean(),
        rvalue::binary(binary::greater(), ty::u8(), number, constant(ty::u8(), 232)),
    );
    let high = cases.own.function("is_high", high.give(is_high));
    let far = it.ty(term::named(far, &[]));
    for value in [5, 232, 233, 255] {
        let made = rvalue::construct(far.clone(), 0, &[constant(ty::u8(), value)]);
        let made = it.set(far.clone(), made);
        let is_high = it.call(ty::boolean(), function(high, &[]), &[made]);
        it.report_as(ty::boolean(), is_high);
    }
    cases.add("ends_of_ranges", " 1 0 1 1 0 0 1 1 exit 0", it.done());
}

/// Enums with more variants than a tag of one byte has numbers. Some have no values, and so no tag.
fn many_variants(cases: &mut Cases) {
    let own = &mut cases.own;
    let never = own.ty("Never", 0, &[], &[], Repr::default());
    // The first variants that have tags are the ones at 6, and at 300.
    for (name, without, plain, expected) in [
        (
            "variants_in_a_niche",
            6,
            252,
            " 1 6 7 255 256 257 258 exit 0",
        ),
        ("variants_far_up", 300, 4, " 1 300 301 302 303 304 exit 0"),
    ] {
        let mut variants = vec![vec![ty::term(0)]; without];
        variants.extend(vec![vec![]; plain]);
        // The spare values of this one's bool are the tags of the others.
        variants.push(vec![ty::boolean()]);
        let terms = [term::named(never, &[])];
        let many = own.ty(
            &format!("Many_{name}"),
            0,
            &terms,
            &variants,
            Repr::default(),
        );
        let mut variant = Builder::new(&[ty::term(0)], ty::u32());
        variant.term(term::named(many, &[]));
        variant.function.hints = [false, true, false];
        let number = variant.set(ty::u32(), rvalue::variant_of(copy(0)));
        let variant = own.function(&format!("variant_{name}"), variant.give(number));

        let mut it = case();
        let many = it.ty(term::named(many, &[]));
        let size = it.set(ty::u64(), rvalue::size_of(many.clone()));
        it.report(size);
        let (first, last) = (without as u32, (without + plain) as u32);
        let numbers = (first..=last).filter(|n| plain < 10 || *n < 8 || *n > 254);
        for n in numbers {
            let fields = vec![constant(ty::boolean(), 1); usize::from(n == last)];
            let made = rvalue::construct(many.clone(), n, &fields);
            let made = it.set(many.clone(), made);
            let number = it.call(ty::u32(), function(variant, &[]), &[made]);
            it.report_as(ty::u32(), number);
        }
        cases.all.push(Case {
            name,
            how: "",
            expected,
        });
        cases.functions.push(own.function(name, it.done()));
    }
}

fn statics(cases: &mut Cases) {
    let own = &mut cases.own;
    let number = own.statics(
        "NUMBER",
        &[],
        ty::u64(),
        initial::scalar(ty::u64(), 7),
        false,
    );
    let bytes = [term::array(ty::u8(), 6)];
    let text = initial::string(ty::term(0), b"a@\"\\\0z");
    let text = own.statics("TEXT", &bytes, ty::term(0), text, false);
    let mut seven = Builder::new(&[], ty::u64());
    seven.function.hints = [false, true, false];
    let seven = own.function("seven", seven.give(u64_of(7)));
    let fields = [ty::non_null(), ty::term(0), ty::non_null(), ty::non_null()];
    let mixed = own.structure("Mixed", 0, &[term::array(ty::u16(), 3)], &fields);
    let terms = [term::named(mixed, &[]), term::array(ty::u16(), 3)];
    let nines = initial::repeat(ty::term(1), 3, initial::scalar(ty::u16(), 9));
    let fields = [
        initial::pointer(number, 0),
        nines,
        initial::pointer(text, 5),
        initial::function(seven, &[]),
    ];
    let mixed = own.statics(
        "MIXED",
        &terms,
        ty::term(0),
        initial::aggregate(ty::term(0), 0, &fields),
        false,
    );
    let writable = own.statics(
        "WRITABLE",
        &[],
        ty::u32(),
        initial::scalar(ty::u32(), 1),
        true,
    );

    let mut it = case();
    let at = it.set(ty::non_null(), rvalue::static_pointer(text));
    let array = it.ty(term::array(ty::u8(), 6));
    for index in 0..6 {
        // An index that is only known when the program runs, and one that is a constant.
        let mut index = u64_of(index);
        for _ in 0..2 {
            let own = place(at.clone(), array.clone(), &[element(index.clone())]);
            let byte = it.set(ty::u8(), rvalue::load(own));
            it.report_as(ty::u8(), byte);
            index = it.set(
                ty::u64(),
                rvalue::intrinsic(intrinsic::black_box(ty::u64()), &[index]),
            );
        }
    }
    cases.add(
        "static_text",
        " 97 97 64 64 34 34 92 92 0 0 122 122 exit 0",
        it.done(),
    );

    let mut it = case();
    let own = it.ty(term::named(id("cases::Mixed"), &[]));
    let at = it.set(ty::non_null(), rvalue::static_pointer(mixed));
    let load = |it: &mut Builder, ty: Code, projections: &[Code]| {
        it.set(
            ty,
            rvalue::load(place(at.clone(), own.clone(), projections)),
        )
    };
    let to_number = load(&mut it, ty::non_null(), &[field(0, 0)]);
    let r = it.set(ty::u64(), rvalue::load(place(to_number, ty::u64(), &[])));
    it.report(r); // 7
    let nine = load(&mut it, ty::u16(), &[field(0, 1), element(u64_of(2))]);
    it.report_as(ty::u16(), nine); // 9
    let to_last = load(&mut it, ty::non_null(), &[field(0, 2)]);
    let last = it.set(ty::u8(), rvalue::load(place(to_last, ty::u8(), &[])));
    it.report_as(ty::u8(), last); // 122
    let to_seven = load(&mut it, ty::non_null(), &[field(0, 3)]);
    let r = it.call(ty::u64(), indirect(to_seven), &[]);
    it.report(r); // 7
    let at = it.set(ty::non_null(), rvalue::static_pointer(writable));
    let spot = place(at, ty::u32(), &[]);
    let old = it.set(ty::u32(), rvalue::load(spot.clone()));
    it.report_as(ty::u32(), old); // 1
    it.add(statement::store(spot.clone(), constant(ty::u32(), 3)));
    let new = it.set(ty::u32(), rvalue::load(spot));
    it.report_as(ty::u32(), new); // 3
    cases.add("static_mixed", " 7 9 122 7 1 3 exit 0", it.done());

    // The tag of an enum in a static, next to a field and alone.
    let own = &mut cases.own;
    let terms = [
        term::of(ty::u32()),
        term::named(id("cases::Option"), &[0]),
        term::named(id("cases::Sparse"), &[]),
    ];
    let nine = initial::scalar(ty::u32(), 9);
    let nine = initial::aggregate(ty::term(1), 1, &[nine]);
    let nine = own.statics("SOME_NINE", &terms, ty::term(1), nine, false);
    let sparse = [1, 2].map(|variant| {
        let initial = initial::aggregate(ty::term(2), variant, &[]);
        own.statics(
            &format!("SPARSE{variant}"),
            &terms,
            ty::term(2),
            initial,
            false,
        )
    });
    let mut it = case();
    for term in &terms {
        it.term(term.clone());
    }
    let at = it.set(ty::non_null(), rvalue::static_pointer(nine));
    let spot = |fields: &[Code]| place(at.clone(), ty::term(1), fields);
    let variant = it.set(ty::u32(), rvalue::variant_at(spot(&[])));
    it.report_as(ty::u32(), variant); // 1
    let value = it.set(ty::u32(), rvalue::load(spot(&[field(1, 0)])));
    it.report_as(ty::u32(), value); // 9
    for own in sparse {
        let at = it.set(ty::non_null(), rvalue::static_pointer(own));
        let spot = place(at.clone(), ty::term(2), &[]);
        let variant = it.set(ty::u32(), rvalue::variant_at(spot));
        it.report_as(ty::u32(), variant);
        let tag = it.set(ty::i16(), rvalue::load(place(at, ty::i16(), &[])));
        it.report_as(ty::i16(), tag); // -7 and 100
    }
    let expected = " 1 9 1 18446744073709551609 2 100 exit 0";
    cases.add("static_enums", expected, it.done());

    // Every thread's copy is aligned as the type asks, starts as zeros and is its own.
    let repr = Repr {
        align: 128,
        ..Repr::default()
    };
    let words = term::array(ty::u64(), 16);
    let aligned = cases.own.ty(
        "Aligned",
        0,
        std::slice::from_ref(&words),
        &[vec![ty::term(0)]],
        repr,
    );
    let mut it = case();
    let mut wrong = u64_of(0);
    let array = it.ty(words);
    let mut or = |it: &mut Builder, more: Code| {
        let sum = rvalue::binary(binary::or(), ty::u64(), wrong.clone(), more);
        wrong = it.set(ty::u64(), sum);
    };
    let pointers = ["LOCAL", "OTHER_LOCAL"].map(|name| {
        let local = cases
            .own
            .thread_local(name, &[term::named(aligned, &[])], ty::term(0));
        it.set(ty::non_null(), rvalue::thread_local_pointer(local))
    });
    for at in &pointers {
        let old = it.set(ty::u64(), rvalue::load(place(at.clone(), ty::u64(), &[])));
        or(&mut it, old);
        let address = it.set(
            ty::u64(),
            rvalue::intrinsic(intrinsic::addr(), std::slice::from_ref(at)),
        );
        let past = rvalue::binary(binary::and(), ty::u64(), address, u64_of(127));
        let past = it.set(ty::u64(), past);
        or(&mut it, past);
    }
    for (at, number) in pointers.iter().zip([5, 6]) {
        let same = rvalue::intrinsic(intrinsic::repeat(array.clone()), &[u64_of(number)]);
        let same = it.set(array.clone(), same);
        it.add(statement::store(
            place(at.clone(), array.clone(), &[]),
            same,
        ));
    }
    for (at, number) in pointers.iter().zip([5, 6]) {
        for index in 0..16 {
            let own = place(at.clone(), array.clone(), &[element(u64_of(index))]);
            let own = it.set(ty::u64(), rvalue::load(own));
            let change = rvalue::binary(binary::xor(), ty::u64(), own, u64_of(number));
            let change = it.set(ty::u64(), change);
            or(&mut it, change);
        }
    }
    let result = it.set(
        ty::u8(),
        rvalue::truncating_cast(ty::u64(), ty::u8(), wrong),
    );
    cases.add_run("thread_locals", "x50", " exit 0", it.give(result));
}

fn tables(cases: &mut Cases) {
    let own = &mut cases.own;
    let shape = own.id("Shape");
    // Each impl has a type, a method and a method with a parameter of its own.
    let mut implement = |name: &str, part: Code, added: u64| {
        let load =
            |it: &mut Builder| it.set(ty::u64(), rvalue::load(place(copy(0), ty::u64(), &[])));
        let mut area = Builder::new(&[ty::raw()], ty::u64());
        let value = load(&mut area);
        let sum = rvalue::binary(binary::add(WRAPPING), ty::u64(), value, u64_of(added));
        let sum = area.set(ty::u64(), sum);
        let area = own.function(&format!("{name}_area"), area.give(sum));
        let mut scaled = Builder::new(&[ty::raw()], ty::u64());
        scaled.function.generics = 1;
        let value = load(&mut scaled);
        let by = scaled.set(ty::u64(), rvalue::const_value(0));
        let product = scaled.set(
            ty::u64(),
            rvalue::binary(binary::mul(WRAPPING), ty::u64(), value, by),
        );
        let scaled = own.function(&format!("{name}_scaled"), scaled.give(product));
        let methods = vec![(area, vec![]), (scaled, vec![])];
        let it = Impl {
            trait_id: shape,
            terms: vec![part],
            parts: vec![0],
            methods,
            ..Impl::default()
        };
        own.implement(name, it)
    };
    let square = implement("square", term::of(ty::u64()), 0);
    let circle = implement("circle", term::array(ty::u8(), 3), 100);

    // It knows its argument's type only by the table.
    let mut describe = Builder::new(&[ty::non_null(), ty::raw()], ty::unit());
    let three = describe.term(term::number(3));
    let area = describe.call(
        ty::u64(),
        method(from_table(copy(0)), shape, 0, &[]),
        &[copy(1)],
    );
    describe.report(area);
    let named = method(from_table(copy(0)), shape, 1, &[known(three)]);
    let scaled = describe.call(ty::u64(), named, &[copy(1)]);
    describe.report(scaled);
    let size = describe.set(ty::u64(), rvalue::size_from(table_part(copy(0), 0)));
    describe.report(size);
    // Opened, its witness is the term after those of the function, and its part the next.
    let size = describe.variable(ty::u64());
    let inner = [statement::assign(
        size,
        rvalue::size_of(ty::term(three + 2)),
    )];
    let opened = statement::with_witness(
        copy(0),
        shape,
        &[term::part(three + 1, 0)],
        &[ty::term(three + 2)],
        &inner,
    );
    describe.add(opened);
    describe.report(copy(size));
    let named = rvalue::function_pointer(method(from_table(copy(0)), shape, 0, &[]));
    let pointer = describe.set(ty::non_null(), named);
    let area = describe.call(ty::u64(), indirect(pointer), &[copy(1)]);
    describe.report(area);
    let describe = own.function("describe", describe.give(unit()));

    let six = own.statics("SIX", &[], ty::u64(), initial::scalar(ty::u64(), 6), false);
    let mut it = case();
    let at = it.set(ty::raw(), rvalue::static_pointer(six));
    for witness in [square, circle] {
        let witness = it.term(term::witness(witness, &[]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        it.call(ty::unit(), function(describe, &[]), &[table, at.clone()]);
    }
    cases.add("tables", " 6 18 8 8 6 106 18 3 3 106 exit 0", it.done());

    // Whether two tables are of one type.
    let own = &mut cases.own;
    let any = own.id("Any");
    let first = own.implement(
        "any_first",
        Impl {
            trait_id: any,
            ..Impl::default()
        },
    );
    let second = own.implement(
        "any_second",
        Impl {
            trait_id: any,
            ..Impl::default()
        },
    );
    let mut same = Builder::new(&[ty::non_null(), ty::non_null()], ty::boolean());
    let answer = same.set(
        ty::boolean(),
        rvalue::is_same(from_table(copy(0)), from_table(copy(1))),
    );
    let same = own.function("same", same.give(answer));
    let mut it = case();
    let tables = [first, second].map(|witness| {
        let witness = it.term(term::witness(witness, &[]));
        it.set(ty::non_null(), rvalue::table_pointer(witness))
    });
    for (a, b) in [(0, 0), (0, 1), (1, 1)] {
        let operands = [tables[a].clone(), tables[b].clone()];
        let answer = it.call(ty::boolean(), function(same, &[]), &operands);
        it.report_as(ty::boolean(), answer);
    }
    cases.add("same_types", " 1 0 1 exit 0", it.done());

    // What nests too deeply is only found missing when the program gets to it. For a part, the impl itself is
    // the first of a chain, so those that it leads to may be 127. For a method, they may be 128.
    let mut generic = Builder::new(&[], ty::u64());
    generic.function.generics = 1;
    let generic = cases.own.function("generic", generic.give(u64_of(4)));
    let deep = cases.own.id("Deep");
    let of_part = |it: &mut Builder, table: Code, _: u64| {
        let size = it.set(ty::u64(), rvalue::size_from(table_part(table, 0)));
        it.report(size);
    };
    let of_method = |it: &mut Builder, table: Code, deep: u64| {
        let result = it.call(ty::u64(), method(from_table(table), deep, 0, &[]), &[]);
        it.report(result);
    };
    let of_pointer = |it: &mut Builder, table: Code, deep: u64| {
        let named = rvalue::function_pointer(method(from_table(table), deep, 0, &[]));
        it.set(ty::non_null(), named);
        it.report(u64_of(2));
    };
    type Use = fn(&mut Builder, Code, u64);
    let uses: [(&str, u32, &str, Use); 6] = [
        ("deep_part_127", 127, " 1 4 exit 0", of_part),
        ("deep_part_128", 128, " 1 exit 203", of_part),
        ("deep_method_128", 128, " 1 4 exit 0", of_method),
        ("deep_method_129", 129, " 1 exit 203", of_method),
        ("deep_pointer_128", 128, " 1 2 exit 0", of_pointer),
        ("deep_pointer_129", 129, " 1 exit 203", of_pointer),
    ];
    for (name, impls, expected, make) in uses {
        let mut terms = vec![term::witness(id("cases::chain_end"), &[])];
        for before in 0..impls - 1 {
            terms.push(term::witness(id("cases::chain_link"), &[before]));
        }
        terms.push(term::part(impls - 1, 0));
        let methods = vec![(generic, vec![impls])];
        let own = Impl {
            trait_id: deep,
            terms,
            parts: vec![impls],
            methods,
            ..Impl::default()
        };
        let own = cases.own.implement(&format!("impl_{name}"), own);
        let mut it = case();
        let witness = it.term(term::witness(own, &[]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        it.report(u64_of(1));
        make(&mut it, table, deep);
        cases.add(name, expected, it.done());
    }
}

/// What tables lack without harm, since nothing gets to it.
fn incomplete_tables(cases: &mut Cases) {
    // No type has this trait, so no value of its `dyn` can be there. The call is still translated.
    let nothing = cases.own.id("Nothing");
    let mut never = Builder::new(&[ty::non_null()], ty::u64());
    let three = never.term(term::number(3));
    let named = method(from_table(copy(0)), nothing, 0, &[known(three)]);
    let result = never.call(ty::u64(), named, &[]);
    let never = cases.own.function("never", never.give(result));
    let mut it = case();
    if_hidden(&mut it, 0, never, &[constant(ty::non_null(), 8)]);
    cases.add("tables_of_no_type", " 1 exit 0", it.done());

    // The first part of one trait is a type, and of another a number, which no table can have.
    let own = &mut cases.own;
    let (typed, numbered) = (own.id("Typed"), own.id("Numbered"));
    let mut five = Builder::new(&[], ty::u64());
    five.function.hints = [false, true, false];
    let five = own.function("five", five.give(u64_of(5)));
    let with_part = |trait_id: u64, part: Code| Impl {
        trait_id,
        terms: vec![part],
        parts: vec![0],
        methods: vec![(five, vec![])],
        ..Impl::default()
    };
    let typed_impl = own.implement("typed", with_part(typed, term::of(ty::u32())));
    let numbered_impl = own.implement("numbered", with_part(numbered, term::number(3)));
    let mut it = case();
    let [of_type, of_number] = [typed_impl, numbered_impl].map(|witness| {
        let witness = it.term(term::witness(witness, &[]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        let hidden = rvalue::intrinsic(intrinsic::black_box(ty::non_null()), &[table]);
        it.set(ty::non_null(), hidden)
    });
    let size = it.set(ty::u64(), rvalue::size_from(table_part(of_type, 0)));
    it.report(size);
    let result = it.call(
        ty::u64(),
        method(from_table(of_number), numbered, 0, &[]),
        &[],
    );
    it.report(result);
    cases.add("tables_with_a_number", " 4 5 exit 0", it.done());

    // One witness of the trait has the argument that its impl takes, and one lacks it.
    let own = &mut cases.own;
    let sized = own.id("Sized");
    let mut size = Builder::new(&[], ty::u64());
    size.function.generics = 1;
    let own_size = size.set(ty::u64(), rvalue::size_of(ty::term(0)));
    let size = own.function("own_size", size.give(own_size));
    let sized_impl = Impl {
        trait_id: sized,
        generics: 1,
        methods: vec![(size, vec![0])],
        ..Impl::default()
    };
    let sized_impl = own.implement("sized", sized_impl);
    let mut it = case();
    let short = it.term(term::of(ty::u16()));
    let whole = it.term(term::witness(sized_impl, &[short]));
    let lacking = it.term(term::witness(sized_impl, &[]));
    it.set(ty::non_null(), rvalue::table_pointer(lacking));
    let table = it.set(ty::non_null(), rvalue::table_pointer(whole));
    let result = it.variable(ty::u64());
    let named = method(known(lacking + 1), sized, 0, &[]);
    let inner = [statement::call(result, named, &[])];
    it.add(statement::with_witness(table, sized, &[], &[], &inner));
    it.report(copy(result));
    cases.add("tables_that_lack_arguments", " 2 exit 0", it.done());
}

/// Declares a function of C that gives a `u64`. Between other parameters it takes values of these named types.
fn takes(own: &mut Crate, name: &str, before: &[Code], named: &[u64], after: &[Code]) {
    let terms = named.iter().map(|id| term::named(*id, &[])).collect();
    let types = (0..named.len() as u32).map(ty::term);
    let all: Vec<Code> = before
        .iter()
        .cloned()
        .chain(types)
        .chain(after.iter().cloned())
        .collect();
    let mut crossing = Crossing::import(name, &all, ty::u64());
    crossing.header.terms = terms;
    let slices = ["RefSlice", "MutSlice"].map(|name| id(&format!("core::slice::{name}")));
    for (at, id) in named.iter().enumerate() {
        let is_slice = slices.contains(id) || *id == super::encode::id("core::str::RefStr");
        crossing.slices[before.len() + at] = is_slice;
    }
    own.cross(&crossing);
}

/// Structs that go to C, wherever its rules put them.
fn structs_to_c(cases: &mut Cases) {
    let own = &mut cases.own;
    let words = term::array(ty::u64(), 5);
    let large = own.structure("Large", 0, &[words], &[ty::term(0)]);
    let pair = own.structure("Pair", 0, &[], &[ty::u64(), ty::u64()]);
    let bytes = own.structure("Bytes", 0, &[term::array(ty::u8(), 12)], &[ty::term(0)]);
    let repr = Repr {
        discriminants: vec![-3, 3],
        tag: Some(5),
        ..Repr::default()
    };
    let sign = own.ty("Sign", 0, &[], &[vec![], vec![]], repr);
    let slices = [
        "core::slice::RefSlice",
        "core::str::RefStr",
        "core::slice::MutSlice",
    ]
    .map(|path| own.slice(path));
    let words = |count: usize| vec![ty::u64(); count];
    let last = ty::i8();
    takes(own, "large", &[], &[large], &[]);
    takes(own, "pair", &[], &[pair], &[]);
    takes(own, "crowded", &words(8), &[pair], &[last]);
    takes(own, "split", &words(7), &[bytes], &[ty::u64()]);
    takes(own, "straddled", &words(7), &slices, &[ty::boolean()]);
    takes(own, "sign", &[], &[sign], &[]);

    let mut it = case();
    let words = it.ty(term::array(ty::u64(), 5));
    let large = it.ty(term::named(large, &[]));
    let fields: Vec<_> = (1..=5).map(u64_of).collect();
    let made = it.set(words.clone(), rvalue::construct(words.clone(), 0, &fields));
    let made = it.set(large.clone(), rvalue::construct(large, 0, &[made]));
    for _ in 0..2 {
        let result = it.call(
            ty::u64(),
            function(import("large"), &[]),
            std::slice::from_ref(&made),
        );
        it.report(result); // 1001 + 5
    }
    let all = it.set(words, rvalue::extract(made, 0, 0));
    let first = it.set(ty::u64(), rvalue::extract(all, 0, 0));
    it.report(first);

    let pair = it.ty(term::named(pair, &[]));
    let made = rvalue::construct(pair.clone(), 0, &[u64_of(7), u64_of(8)]);
    let made = it.set(pair, made);
    let result = it.call(
        ty::u64(),
        function(import("pair"), &[]),
        std::slice::from_ref(&made),
    );
    it.report(result);
    let mut operands: Vec<_> = (1..=8).map(u64_of).collect();
    operands.extend([made, constant(ty::i8(), 0xf9)]);
    let result = it.call(ty::u64(), function(import("crowded"), &[]), &operands);
    it.report(result);

    let array = it.ty(term::array(ty::u8(), 12));
    let fields: Vec<_> = (1..=12).map(|n| constant(ty::u8(), n)).collect();
    let made = it.set(array.clone(), rvalue::construct(array, 0, &fields));
    let bytes = it.ty(term::named(bytes, &[]));
    let made = it.set(bytes.clone(), rvalue::construct(bytes, 0, &[made]));
    let mut operands: Vec<_> = (1..=7).map(u64_of).collect();
    operands.extend([made, u64_of(9)]);
    let result = it.call(ty::u64(), function(import("split"), &[]), &operands);
    it.report(result); // 100 + 120 + 9

    let mut operands: Vec<_> = (1..=7).map(u64_of).collect();
    for (own, count) in slices.into_iter().zip([2, 3, 4]) {
        let slice = it.ty(term::named(own, &[]));
        let text = it.set(ty::non_null(), rvalue::static_pointer(id("cases::TEXT")));
        let fields = [text, constant(ty::usize(), count)];
        operands.push(it.set(slice.clone(), rvalue::construct(slice, 0, &fields)));
    }
    operands.push(constant(ty::boolean(), 1));
    let result = it.call(ty::u64(), function(import("straddled"), &[]), &operands);
    it.report(result); // 97 * 100000 + 2 * 10000 + 97 * 100 + 3 * 10 + 1 + 4

    let sign = it.ty(term::named(sign, &[]));
    for variant in [0, 1] {
        let made = it.set(sign.clone(), rvalue::construct(sign.clone(), variant, &[]));
        let hidden = rvalue::intrinsic(intrinsic::black_box(sign.clone()), &[made]);
        let made = it.set(sign.clone(), hidden);
        let result = it.call(ty::u64(), function(import("sign"), &[]), &[made]);
        it.report(result);
    }
    let expected = " 1006 1006 1 78 78 229 9729735 1 2 exit 0";
    cases.add("structs_to_c", expected, it.done());
}

/// Functions of the program that C calls by a pointer.
fn calls_from_c(cases: &mut Cases) {
    let own = &mut cases.own;
    own.import("enter", &[ty::raw()], ty::u64());
    own.import("enter_with_more_bits", &[ty::raw()], ty::u64());
    let mut it = Builder::new(&[ty::boolean(), ty::i8()], ty::unit());
    let [slice, pair, large, bytes] = [
        id("core::slice::RefSlice"),
        id("cases::Pair"),
        id("cases::Large"),
        id("cases::Bytes"),
    ]
    .map(|named| it.ty(term::named(named, &[])));
    it.function
        .parameters
        .extend([slice.clone(), pair, large, slice]);
    it.function.result = bytes.clone();
    it.report_as(ty::boolean(), copy(0));
    it.report_as(ty::i8(), copy(1));
    let [empty, bytes_of_c] =
        [2, 5].map(|slice| it.set(ty::non_null(), rvalue::extract(copy(slice), 0, 0)));
    let address = it.set(ty::usize(), rvalue::intrinsic(intrinsic::addr(), &[empty]));
    it.report(address);
    for index in 0..3 {
        let byte = place(bytes_of_c.clone(), ty::u8(), &[further(u64_of(index))]);
        let byte = it.set(ty::u8(), rvalue::load(byte));
        it.report_as(ty::u8(), byte);
    }
    for slice in [2, 5] {
        let length = it.set(ty::usize(), rvalue::extract(copy(slice), 0, 1));
        it.report(length);
    }
    let second = it.set(ty::u64(), rvalue::extract(copy(3), 0, 1));
    it.report(second);
    let words = it.ty(term::array(ty::u64(), 5));
    let words = it.set(words, rvalue::extract(copy(4), 0, 0));
    let last = it.set(ty::u64(), rvalue::extract(words, 0, 4));
    it.report(last);
    let array = it.ty(term::array(ty::u8(), 12));
    let fields: Vec<_> = (1..=12).map(|n| constant(ty::u8(), n)).collect();
    let made = it.set(array.clone(), rvalue::construct(array, 0, &fields));
    let made = it.set(bytes.clone(), rvalue::construct(bytes, 0, &[made]));
    let entered = own.function("entered", it.give(made));

    // It gives the second or the third, as the first says.
    let mut it = Builder::new(&[ty::boolean(), ty::i8(), ty::i16()], ty::i8());
    let narrow = rvalue::truncating_cast(ty::i16(), ty::i8(), copy(2));
    let narrow = it.set(ty::i8(), narrow);
    it.add(statement::cond(copy(0), &[statement::give(narrow)], &[]));
    let small = own.function("entered_with_more_bits", it.give(copy(1)));

    let mut it = case();
    for (name, function_id) in [("enter", entered), ("enter_with_more_bits", small)] {
        let pointer = it.set(ty::raw(), rvalue::c_function_pointer(function_id));
        let result = it.call(ty::u64(), function(import(name), &[]), &[pointer]);
        it.report(result);
    }
    // The second is -3. The third is the address that the official compiler gives the empty slice, since C gives none.
    let expected = " 1 18446744073709551613 4096 5 6 9 0 3 8 5 112 1 exit 0";
    cases.add("calls_from_c", expected, it.done());
}

/// Each way in which an impl has a constant.
fn impl_constants(cases: &mut Cases) {
    let own = &mut cases.own;
    let two = own.id("TwoNumbers");
    let numbers = [("ELEVEN", 11), ("THIRTEEN", 13)].map(|(name, n)| {
        let initial = initial::scalar(ty::u64(), n);
        impl_constant::in_static(own.statics(name, &[], ty::u64(), initial, false))
    });
    let both = Impl {
        trait_id: two,
        constants: numbers.to_vec(),
        ..Impl::default()
    };
    let both = own.implement("both", both);
    let one = own.id("OneNumber");
    let given = Impl {
        trait_id: one,
        generics: 2,
        constants: vec![impl_constant::parameter(1)],
        ..Impl::default()
    };
    let given = own.implement("given", given);
    let forwards = Impl {
        trait_id: two,
        generics: 2,
        constants: vec![
            impl_constant::forwarded(1, one, 0),
            impl_constant::forwarded(0, two, 1),
        ],
        ..Impl::default()
    };
    let forwards = own.implement("forwards", forwards);
    let mut it = case();
    let both = it.term(term::witness(both, &[]));
    let numbers = [21, 34].map(|n| it.term(term::number(n)));
    let given = it.term(term::witness(given, &numbers));
    let forwards = it.term(term::witness(forwards, &[both, given]));
    for (witness, trait_id, index) in [
        (both, two, 0),
        (both, two, 1),
        (given, one, 0),
        (forwards, two, 0),
        (forwards, two, 1),
    ] {
        let number = it.variable(ty::u64());
        let source = known(witness);
        it.add(statement::read_constant(number, source, trait_id, index));
        it.report(copy(number));
    }
    cases.add("impl_constants", " 11 13 34 34 13 exit 0", it.done());
}

/// The same constants, by a table that hides which type has them. The trait has parts and methods too, and code
/// also looks for the table among all of the trait's, so that everything in a table has its place.
fn constants_of_a_dyn(cases: &mut Cases) {
    let own = &mut cases.own;
    let named = own.id("Named");
    let mut implement = |name: &str, number: u64, letter: u64, size: u64| {
        let word = initial::scalar(ty::u64(), number.into());
        let word = own.statics(&format!("{name}_WORD"), &[], ty::u64(), word, false);
        let pair = initial::aggregate(
            ty::term(0),
            0,
            &[letter, letter + 1].map(|n| initial::scalar(ty::u8(), n.into())),
        );
        let bytes = [term::array(ty::u8(), 2)];
        let pair = own.statics(&format!("{name}_PAIR"), &bytes, ty::term(0), pair, false);
        let mut method = Builder::new(&[], ty::u64());
        method.function.hints = [false, true, false];
        let method = method.give(u64_of(number * 10));
        let method = own.function(&format!("{name}_method"), method);
        let it = Impl {
            trait_id: named,
            generics: 1,
            terms: vec![term::array(ty::u8(), size), term::of(ty::u16())],
            parts: vec![1, 2],
            constants: vec![
                impl_constant::in_static(word),
                impl_constant::parameter(0),
                impl_constant::in_static(pair),
            ],
            methods: vec![(method, vec![])],
        };
        own.implement(name, it)
    };
    let all = [
        (implement("first", 5, 65, 3), 1000),
        (implement("second", 6, 75, 4), 2000),
        (implement("third", 7, 85, 5), 3000),
    ];

    let mut show = Builder::new(&[ty::non_null()], ty::unit());
    show.function.hints = [false, true, false];
    let pair = show.ty(term::array(ty::u8(), 2));
    let read = |it: &mut Builder, own: Code, index: u32| {
        let local = it.variable(own);
        let source = from_table(copy(0));
        it.add(statement::read_constant(local, source, named, index));
        copy(local)
    };
    for index in 0..2 {
        let number = read(&mut show, ty::u64(), index);
        show.report(number);
    }
    let pair = read(&mut show, pair, 2);
    for index in 0..2 {
        let byte = show.set(ty::u8(), rvalue::extract(pair.clone(), 0, index));
        show.report_as(ty::u8(), byte);
    }
    for index in 0..2 {
        let size = rvalue::size_from(table_part(copy(0), index));
        let size = show.set(ty::u64(), size);
        show.report(size);
    }
    let called = method(from_table(copy(0)), named, 0, &[]);
    let result = show.call(ty::u64(), called, &[]);
    show.report(result);
    // Opened, its witness is the term after that of the function.
    let number = show.variable(ty::u64());
    let inner = [statement::read_constant(number, known(1), named, 1)];
    show.add(statement::with_witness(copy(0), named, &[], &[], &inner));
    show.report(copy(number));
    let show = own.function("show_constants", show.give(unit()));

    let mut it = case();
    for (own, number) in all {
        let number = it.term(term::number(number));
        let witness = it.term(term::witness(own, &[number]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        it.call(ty::unit(), function(show, &[]), &[table]);
    }
    let expected =
        " 5 1000 65 66 3 2 50 1000 6 2000 75 76 4 2 60 2000 7 3000 85 86 5 2 70 3000 exit 0";
    cases.add("constants_of_a_dyn", expected, it.done());

    // No type has this trait, so nothing gets to where its constant is read.
    let nothing = cases.own.id("NothingNamed");
    let mut never = Builder::new(&[ty::non_null()], ty::u64());
    let number = never.variable(ty::u64());
    let source = from_table(copy(0));
    never.add(statement::read_constant(number, source, nothing, 0));
    let never = cases.own.function("never_named", never.give(copy(number)));
    let mut it = case();
    if_hidden(&mut it, 0, never, &[constant(ty::non_null(), 8)]);
    cases.add("constants_of_no_type", " 1 exit 0", it.done());
}

/// Three `dyn`s whose tables have one trait, as all have in the official compiler that are of as many traits. The code that
/// opens a table of one is also made for the witnesses in the tables of the others, which lack what it uses. No such table
/// gets there.
fn one_trait_for_several_dyns(cases: &mut Cases) {
    let own = &mut cases.own;
    let [first, second, tables] = ["ByFirst", "BySecond", "Tables"].map(|name| own.id(name));
    let giving = |number: u64| Builder::new(&[], ty::u64()).give(constant(ty::u64(), number));
    let [seven, eleven] = [7, 11].map(|n| own.function(&format!("gives_{n}"), giving(n)));
    let seventy = initial::scalar(ty::u64(), 70);
    let seventy = own.statics("SEVENTY", &[], ty::u64(), seventy, false);
    let impls = [
        Impl {
            trait_id: first,
            terms: vec![term::of(ty::u8()), term::of(ty::u32())],
            parts: vec![0, 1],
            constants: vec![impl_constant::in_static(seventy)],
            methods: vec![(seven, vec![])],
            ..Impl::default()
        },
        Impl {
            trait_id: second,
            methods: vec![(eleven, vec![])],
            ..Impl::default()
        },
    ];
    let [as_first, as_second] = impls.map(|it| {
        let name = format!("of_{}", it.trait_id);
        let witness = own.implement(&name, it);
        let table = Impl {
            trait_id: tables,
            terms: vec![term::of(ty::u8()), term::witness(witness, &[])],
            parts: vec![0, 1],
            ..Impl::default()
        };
        own.implement(&format!("table_{name}"), table)
    });

    // The witness that a table has is the term 0 in a scope, and what the table is for is a part of it.
    let inside = [term::part(0, 1)];
    let mut it = Builder::new(&[], ty::u64());
    it.function.generics = 1;
    it.function.hints = [false, true, false];
    let result = it.call(ty::u64(), method(known(0), first, 0, &[]), &[]);
    let generic = own.function("by_witness", it.give(result));

    let mut it = Builder::new(&[ty::non_null()], ty::unit());
    it.function.hints = [false, true, false];
    let [called, read, passed, size] = [(); 4].map(|()| it.variable(ty::u64()));
    let scope =
        |terms: &[Code], body: Code| statement::with_witness(copy(0), tables, terms, &[], &[body]);
    let size_of = rvalue::size_of(ty::term(2));
    let with_part = [term::part(0, 1), term::part(1, 1)];
    it.add(scope(
        &inside,
        statement::call(called, method(known(1), first, 0, &[]), &[]),
    ));
    it.add(scope(
        &inside,
        statement::read_constant(read, known(1), first, 0),
    ));
    it.add(scope(
        &inside,
        statement::call(passed, function(generic, &[known(1)]), &[]),
    ));
    it.add(scope(&with_part, statement::assign(size, size_of)));
    for local in [called, read, passed, size] {
        it.report(copy(local));
    }
    let use_first = own.function("use_first", it.give(unit()));

    let mut it = Builder::new(&[ty::non_null()], ty::unit());
    it.function.hints = [false, true, false];
    let called = it.variable(ty::u64());
    it.add(scope(
        &inside,
        statement::call(called, method(known(1), second, 0, &[]), &[]),
    ));
    it.report(copy(called));
    let use_second = own.function("use_second", it.give(unit()));

    // The same part of a third `dyn` is a type, and no witness.
    let table = Impl {
        trait_id: tables,
        terms: vec![term::of(ty::u8()), term::of(ty::u16())],
        parts: vec![0, 1],
        ..Impl::default()
    };
    let as_type = own.implement("table_of_a_type", table);
    let mut it = Builder::new(&[ty::non_null()], ty::unit());
    it.function.hints = [false, true, false];
    let size = it.variable(ty::u64());
    it.add(scope(
        &inside,
        statement::assign(size, rvalue::size_of(ty::term(1))),
    ));
    it.report(copy(size));
    let use_type = own.function("use_type", it.give(unit()));

    let mut it = case();
    let uses = [
        (use_first, as_first),
        (use_second, as_second),
        (use_type, as_type),
    ];
    for (user, table) in uses {
        let witness = it.term(term::witness(table, &[]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        it.call(ty::unit(), function(user, &[]), &[table]);
    }
    cases.add(
        "one_trait_for_several_dyns",
        " 7 70 7 4 11 2 exit 0",
        it.done(),
    );
}

/// Two `dyn`s of one trait with other arguments, so that its method takes a value of another type in each. The code that opens
/// a table of one is also made for the witnesses of the other.
fn one_trait_with_other_arguments(cases: &mut Cases) {
    let own = &mut cases.own;
    let [taking, tables] = ["Taking", "TakingTables"].map(|name| own.id(name));
    let mut user = |name: &str, given: Code, wide: Code, value: Code| {
        let mut it = Builder::new(&[given], ty::u64());
        let result = it.set(ty::u64(), wide);
        let take = own.function(&format!("take_{name}"), it.give(result));
        let witness = Impl {
            trait_id: taking,
            methods: vec![(take, vec![])],
            ..Impl::default()
        };
        let witness = own.implement(&format!("taking_{name}"), witness);
        let table = Impl {
            trait_id: tables,
            terms: vec![term::witness(witness, &[])],
            parts: vec![0],
            ..Impl::default()
        };
        let table = own.implement(&format!("taking_table_{name}"), table);
        // A generic function may be given the witness of either table by the scope below.
        let mut it = Builder::new(&[], ty::u64());
        it.function.generics = 1;
        it.function.hints = [false, true, false];
        let result = it.call(
            ty::u64(),
            method(known(0), taking, 0, &[]),
            std::slice::from_ref(&value),
        );
        let generic = own.function(&format!("give_{name}"), it.give(result));
        let mut it = Builder::new(&[ty::non_null()], ty::u64());
        it.function.hints = [false, true, false];
        let [direct, passed] = [(); 2].map(|()| it.variable(ty::u64()));
        let calls = [
            statement::call(direct, method_of_part(taking), &[value]),
            statement::call(passed, function(generic, &[known(1)]), &[]),
        ];
        let inside = [term::part(0, 0)];
        it.add(statement::with_witness(
            copy(0),
            tables,
            &inside,
            &[],
            &calls,
        ));
        let sum = rvalue::binary(binary::add(WRAPPING), ty::u64(), copy(direct), copy(passed));
        let sum = it.set(ty::u64(), sum);
        (table, own.function(&format!("use_{name}"), it.give(sum)))
    };
    let widened = rvalue::cast(ty::u8(), ty::u64(), copy(0));
    let all = [
        user("byte", ty::u8(), widened, constant(ty::u8(), 7)),
        user("word", ty::u64(), rvalue::operand(copy(0)), u64_of(700)),
    ];
    let mut it = case();
    for (table, user) in all {
        let witness = it.term(term::witness(table, &[]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        let result = it.call(ty::u64(), function(user, &[]), &[table]);
        it.report(result);
    }
    cases.add(
        "one_trait_with_other_arguments",
        " 14 1400 exit 0",
        it.done(),
    );
}

/// The first method of a trait, whose witness is the first part of the one that a table has.
fn method_of_part(trait_id: u64) -> Code {
    method(known(1), trait_id, 0, &[])
}

/// Calls a function that gives a `u64`, if this number isn't 0. The compiler can't know that it is. Then this
/// reports 1.
fn if_hidden(it: &mut Builder, number: u64, callee: u64, operands: &[Code]) {
    let hidden = rvalue::intrinsic(
        intrinsic::black_box(ty::boolean()),
        &[constant(ty::boolean(), number)],
    );
    let test = it.set(ty::boolean(), hidden);
    let result = it.variable(ty::u64());
    let call = statement::call(result, function(callee, &[]), operands);
    it.add(statement::cond(test, &[call], &[]));
    it.report(u64_of(1));
}

fn many_bytes(cases: &mut Cases) {
    let bytes = [term::array(ty::u64(), 2)];
    let zeros = initial::repeat(ty::term(0), 2, initial::scalar(ty::u64(), 0));
    let bytes = cases.own.statics("BYTES", &bytes, ty::term(0), zeros, true);
    let mut it = case();
    let first = it.set(ty::raw(), rvalue::static_pointer(bytes));
    let after = |it: &mut Builder, by: u64| {
        let at = place(first.clone(), ty::u8(), &[further(u64_of(by))]);
        it.set(ty::raw(), rvalue::address_of(at))
    };
    let (next, second) = (after(&mut it, 1), after(&mut it, 8));
    let show = |it: &mut Builder, at: &Code| {
        let number = rvalue::load(place(at.clone(), ty::u64(), &[]));
        let number = it.set(ty::u64(), number);
        it.report(number);
    };
    let nothing = it.variable(ty::unit());
    let start = u64_of(0x0807_0605_0403_0201);
    it.add(statement::store(
        place(first.clone(), ty::u64(), &[]),
        start,
    ));
    let operands = [next.clone(), first.clone(), u64_of(7)];
    it.add(statement::bulk(nothing, COPY_BYTES, &operands));
    show(&mut it, &first); // 1 1 2 3 4 5 6 7
    let operands = [second.clone(), first.clone(), u64_of(8)];
    it.add(statement::bulk(nothing, COPY_NONOVERLAPPING, &operands));
    show(&mut it, &second); // The same.
    let operands = [first.clone(), constant(ty::u8(), 5), u64_of(2)];
    it.add(statement::bulk(nothing, FILL_BYTES, &operands));
    show(&mut it, &first); // 5 5 2 3 4 5 6 7
    let order = it.variable(ty::i8());
    for (a, b, count) in [
        (&first, &second, 8), // 1
        (&second, &first, 8), // -1
        (&first, &first, 8),  // 0
        (&first, &next, 1),   // 0
    ] {
        let operands = [a.clone(), b.clone(), u64_of(count)];
        it.add(statement::bulk(order, COMPARE_BYTES, &operands));
        it.report_as(ty::i8(), copy(order));
    }
    let expected = " 506097522914230529 506097522914230529 506097522914231557 1 18446744073709551615 0 0 exit 0";
    cases.add("many_bytes", expected, it.done());
}

fn control(cases: &mut Cases) {
    // Adds up the numbers below 10 in memory, in a loop that is left from the inside.
    let mut it = case();
    let (at, n) = (it.variable(ty::raw()), it.variable(ty::u64()));
    let (is_last, sum) = (it.variable(ty::boolean()), it.variable(ty::u64()));
    let spot = || place(copy(at), ty::u64(), &[]);
    let add = |a, b| rvalue::binary(binary::add(WRAPPING), ty::u64(), a, b);
    let unused = it.variable(ty::unit());
    let round = [
        statement::assign(
            is_last,
            rvalue::binary(binary::equal(), ty::u64(), copy(n), u64_of(10)),
        ),
        statement::assign(sum, rvalue::load(spot())),
        statement::cond(
            copy(is_last),
            &[
                statement::call(unused, function(import("report"), &[]), &[copy(sum)]),
                statement::exit(1),
            ],
            &[],
        ),
        statement::assign(sum, add(copy(sum), copy(n))),
        statement::store(spot(), copy(sum)),
        statement::assign(n, add(copy(n), u64_of(1))),
        statement::exit(0),
    ];
    let inner = [
        statement::store(spot(), u64_of(0)),
        statement::repeat(&round),
    ];
    it.add(statement::assign(n, rvalue::operand(u64_of(0))));
    it.add(statement::block(&[statement::with_storage(
        at,
        ty::u64(),
        &inner,
    )]));
    it.report(copy(n));
    cases.add("loops", " 45 10 exit 0", it.done());

    // A coroutine goes on from the label whose number its state has.
    let state = cases
        .own
        .statics("STATE", &[], ty::u32(), initial::scalar(ty::u32(), 0), true);
    let mut coroutine = Builder::new(&[ty::raw()], ty::u64());
    let tag = coroutine.variable(ty::u32());
    let spot = place(copy(0), ty::u32(), &[]);
    coroutine.function.resume = Some((spot.clone(), tag, 2));
    coroutine.add(statement::label(0));
    coroutine.report(u64_of(1));
    coroutine.add(statement::store(spot, constant(ty::u32(), 1)));
    coroutine.add(statement::give(u64_of(5)));
    coroutine.add(statement::label(1));
    coroutine.report(u64_of(2));
    coroutine.report_as(ty::u32(), copy(tag));
    let coroutine = cases.own.function("coroutine", coroutine.give(u64_of(6)));
    let mut it = case();
    let at = it.set(ty::raw(), rvalue::static_pointer(state));
    for _ in 0..2 {
        let result = it.call(
            ty::u64(),
            function(coroutine, &[]),
            std::slice::from_ref(&at),
        );
        it.report(result);
    }
    cases.add("coroutines", " 1 5 2 1 6 exit 0", it.done());

    // C gets each number with its sign, and a slice as an address and a length.
    let slice = cases
        .own
        .structure("Slice", 0, &[], &[ty::non_null(), ty::u64()]);
    let small = [ty::boolean(), ty::u8(), ty::i8(), ty::u16(), ty::i16()];
    takes(&mut cases.own, "received", &small, &[slice], &[]);
    let mut it = case();
    let slice = it.ty(term::named(slice, &[]));
    let bytes = it.set(ty::non_null(), rvalue::static_pointer(id("cases::TEXT")));
    let slice = it.set(
        slice.clone(),
        rvalue::construct(slice, 0, &[bytes, u64_of(2)]),
    );
    let small = |ty: fn() -> Code, bits: u64| {
        rvalue::intrinsic(intrinsic::black_box(ty()), &[constant(ty(), bits)])
    };
    let operands = [
        it.set(ty::boolean(), small(ty::boolean, 1)),
        it.set(ty::u8(), small(ty::u8, 250)),
        it.set(ty::i8(), small(ty::i8, 0xfd)),
        it.set(ty::u16(), small(ty::u16, 65000)),
        it.set(ty::i16(), small(ty::i16, 0xfed4)),
        slice,
    ];
    let result = it.call(ty::u64(), function(import("received"), &[]), &operands);
    it.report(result); // 97 + 64
    cases.add("imports", " 161 exit 0", it.done());
}

fn atomics(cases: &mut Cases) {
    let counter = cases.own.statics(
        "COUNTER",
        &[],
        ty::i32(),
        initial::scalar(ty::i32(), 10),
        true,
    );
    let mut it = case();
    let at = it.set(ty::raw(), rvalue::static_pointer(counter));
    let number = |n: u64| constant(ty::i32(), n);
    let mut change = |name: Code, operands: &[Code]| {
        let all: Vec<Code> = [std::slice::from_ref(&at), operands].concat();
        let old = it.set(ty::i32(), rvalue::intrinsic(name, &all));
        it.report_as(ty::i32(), old);
    };
    let (weak, strong) = (ACQUIRE_RELEASE, SEQ_CST);
    change(
        intrinsic::fetch(binary::add(WRAPPING), weak, ty::i32()),
        &[number(5)],
    ); // 10
    change(intrinsic::swap(strong, ty::i32()), &[number(20)]); // 15
    change(
        intrinsic::compare_exchange(weak, ty::i32()),
        &[number(20), number(21)],
    ); // 20
    change(
        intrinsic::compare_exchange(strong, ty::i32()),
        &[number(3), number(4)],
    ); // 21
    change(
        intrinsic::fetch(binary::min(STRICT), strong, ty::i32()),
        &[number(0xffff_fffb)],
    ); // 21
    change(intrinsic::atomic_load(weak, ty::i32()), &[]); // -5
    let nothing = it.variable(ty::unit());
    it.add(statement::assign(
        nothing,
        rvalue::intrinsic(intrinsic::fence(), &[]),
    ));
    let store = rvalue::intrinsic(
        intrinsic::atomic_store(weak, ty::i32()),
        &[at.clone(), number(8)],
    );
    it.add(statement::assign(nothing, store));
    let new = rvalue::intrinsic(intrinsic::atomic_load(strong, ty::i32()), &[at]);
    let new = it.set(ty::i32(), new);
    it.report_as(ty::i32(), new); // 8
    cases.add(
        "atomics",
        " 10 15 20 21 21 18446744073709551611 8 exit 0",
        it.done(),
    );
}

/// A `bool` has no other bits than its lowest, also after a `nand`.
fn atomics_on_bools(cases: &mut Cases) {
    let initial = initial::scalar(ty::boolean(), 0);
    let flag = cases.own.statics("FLAG", &[], ty::boolean(), initial, true);
    let mut it = case();
    let at = it.set(ty::raw(), rvalue::static_pointer(flag));
    let nothing = it.variable(ty::unit());
    for order in [ACQUIRE_RELEASE, SEQ_CST] {
        for (op, start, operand) in [
            (binary::nand(), 0, 0), // 0, and then 1
            (binary::nand(), 0, 1), // 0 1
            (binary::nand(), 1, 0), // 1 1
            (binary::nand(), 1, 1), // 1 0
            (binary::and(), 1, 0),  // 1 0
            (binary::or(), 0, 1),   // 0 1
            (binary::xor(), 1, 1),  // 1 0
        ] {
            let hidden = |it: &mut Builder, bit: u64| {
                let bit = [constant(ty::boolean(), bit)];
                let hidden = rvalue::intrinsic(intrinsic::black_box(ty::boolean()), &bit);
                it.set(ty::boolean(), hidden)
            };
            let [start, operand] = [start, operand].map(|bit| hidden(&mut it, bit));
            let store = intrinsic::atomic_store(order, ty::boolean());
            let store = rvalue::intrinsic(store, &[at.clone(), start]);
            it.add(statement::assign(nothing, store));
            let fetch = intrinsic::fetch(op, order, ty::boolean());
            let fetch = rvalue::intrinsic(fetch, &[at.clone(), operand]);
            let old = it.set(ty::boolean(), fetch);
            it.report_as(ty::boolean(), old);
            // The whole byte.
            let new = it.set(ty::u8(), rvalue::load(place(at.clone(), ty::u8(), &[])));
            it.report_as(ty::u8(), new);
        }
    }
    let expected = " 0 1 0 1 1 1 1 0 1 0 0 1 1 0 0 1 0 1 1 1 1 0 1 0 0 1 1 0 exit 0";
    cases.add("atomics_on_bools", expected, it.done());
}

fn names(cases: &mut Cases) {
    // Names that are the same for longer than a symbol keeps, and characters that a symbol can't have.
    let long = "n".repeat(1000);
    let names = [
        format!("{long}::first"),
        format!("{long}::second"),
        "\"\\@\u{e9}\n".to_string(),
    ];
    let mut it = case();
    for (number, name) in (1..).zip(&names) {
        let mut own = Builder::new(&[], ty::u64());
        own.function.hints = [false, true, false];
        let own = cases.own.function(name, own.give(u64_of(number)));
        let result = it.call(ty::u64(), function(own, &[]), &[]);
        it.report(result);
    }
    cases.add("names", " 1 2 3 exit 0", it.done());
}

/// Lanes of one vector, at places that are the lanes of another. Together they are a third one, whose lanes are shorter. LLVM takes
/// the vectors for one lookup of bytes in a table, though the first one has no table of bytes.
fn lanes_at_variable_places(cases: &mut Cases) {
    let mut it = case();
    let hide = |ty: &Code, value| rvalue::intrinsic(intrinsic::black_box(ty.clone()), &[value]);
    let table = it.ty(term::simd(ty::u16(), 8));
    let bytes = it.ty(term::simd(ty::u8(), 8));
    let vector_of = |it: &mut Builder, own: &Code, lane: fn() -> Code, all: [u64; 8]| {
        let all = all.map(|n| constant(lane(), n));
        let value = it.set(own.clone(), rvalue::construct(own.clone(), 0, &all));
        it.set(own.clone(), hide(own, value))
    };
    let numbers = [200, 201, 202, 203, 204, 205, 206, 207];
    let numbers = vector_of(&mut it, &table, ty::u16, numbers);
    let places = vector_of(&mut it, &bytes, ty::u8, [7, 0, 6, 1, 5, 2, 4, 3]);
    let found: Vec<Code> = (0..8)
        .map(|lane| {
            let own = vector::get_lane(places.clone(), constant(ty::u64(), lane));
            let place = it.set_vector(ty::u8(), own);
            let place = it.set(ty::u64(), rvalue::cast(ty::u8(), ty::u64(), place));
            let number = it.set_vector(ty::u16(), vector::get_lane(numbers.clone(), place));
            it.set(ty::u8(), rvalue::cast(ty::u16(), ty::u8(), number))
        })
        .collect();
    let found = it.set(bytes.clone(), rvalue::construct(bytes.clone(), 0, &found));
    let found = it.set(bytes.clone(), hide(&bytes, found));
    for lane in 0..8 {
        let own = vector::get_lane(found.clone(), constant(ty::u64(), lane));
        let own = it.set_vector(ty::u8(), own);
        it.report_as(ty::u8(), own);
    }
    // The number of a lane is never negative, also if its type is short.
    let many = it.ty(term::simd(ty::u16(), 256));
    let numbers = it.set_vector(many, vector::lane_indices());
    let place = it.set(ty::u8(), hide(&ty::u8(), constant(ty::u8(), 200)));
    let number = it.set_vector(ty::u16(), vector::get_lane(numbers, place));
    it.report_as(ty::u16(), number);
    let expected = " 207 200 206 201 205 202 204 203 200 exit 0";
    cases.add("lanes_at_variable_places", expected, it.done());
}

fn vectors(cases: &mut Cases) {
    let mut it = case();
    let numbers = |it: &mut Builder, lane: fn() -> Code, count: u32, added: u64| {
        let own = it.ty(term::simd(lane(), count));
        let indices = it.set_vector(own.clone(), vector::lane_indices());
        let sum = rvalue::binary(
            binary::add(WRAPPING),
            lane(),
            indices,
            constant(lane(), added),
        );
        (own.clone(), it.set_vector(own, vector::each_lane(sum)))
    };
    let total = |it: &mut Builder, lane: fn() -> Code, source: Code| {
        let zero = constant(lane(), 0);
        let sum = it.set_vector(lane(), vector::fold(binary::add(WRAPPING), zero, source));
        it.report_as(lane(), sum);
    };
    let (_, all) = numbers(&mut it, ty::u32, 4, 10);
    total(&mut it, ty::u32, all); // 10 + 11 + 12 + 13
    for (lane, count, added) in [(ty::u8 as fn() -> Code, 16, 8), (ty::u16, 4, 2)] {
        // An index past the end gives 0.
        let (own, table) = numbers(&mut it, lane, count, 1);
        let (_, indices) = numbers(&mut it, lane, count, added);
        let found = it.set_vector(own, vector::swizzle(table, indices));
        total(&mut it, lane, found); // 9 + .. + 16, and 3 + 4
    }
    // Indices that are wider than an address. Only their low half is in range.
    let (_, table) = numbers(&mut it, ty::u64, 2, 5);
    let wide = it.ty(term::simd(ty::u128(), 2));
    let indices = [1, (1 << 64) + 1].map(|n| wide_constant(ty::u128(), n));
    let indices = it.set(wide.clone(), rvalue::construct(wide, 0, &indices));
    let own = it.ty(term::simd(ty::u64(), 2));
    let found = it.set_vector(own, vector::swizzle(table, indices));
    total(&mut it, ty::u64, found); // 6 + 0
    // More lanes than any other vector here has.
    let (_, many) = numbers(&mut it, ty::u16, 512, 0);
    total(&mut it, ty::u16, many); // 511 * 512 / 2 - 65536
    cases.add("vectors", " 46 100 7 6 65280 exit 0", it.done());

    // Generic code may do what only fewer lanes can, if it doesn't get there with more.
    let mut signs = Builder::new(&[], ty::u64());
    signs.function.generics = 1;
    let lane = signs.term(term::of(ty::i8()));
    let own = signs.ty(term::simd_of(lane, 0));
    let numbers = signs.set_vector(own.clone(), vector::lane_indices());
    let moved = binary::sub(WRAPPING);
    let moved = rvalue::binary(moved, ty::i8(), numbers, constant(ty::i8(), 5));
    let moved = signs.set_vector(own, vector::each_lane(moved));
    let bits = signs.set_vector(ty::u64(), vector::to_bitmask(moved));
    let signs = cases.own.function("signs", signs.give(bits));
    let mut it = case();
    for count in [1, 8, 64] {
        let count = it.term(term::number(count));
        let bits = it.call(ty::u64(), function(signs, &[known(count)]), &[]);
        it.report(bits); // The first five are negative.
    }
    let mut never = Builder::new(&[], ty::u64());
    let count = never.term(term::number(1024));
    let bits = never.call(ty::u64(), function(signs, &[known(count)]), &[]);
    let never = cases.own.function("too_many_signs", never.give(bits));
    if_hidden(&mut it, 0, never, &[]);
    cases.add("bitmasks", " 1 31 31 1 exit 0", it.done());
}

/// A function whose frame is larger than what is left of the stack and the guard after it. It writes to the
/// first byte of an array, which is the last that a stack gets to.
pub fn deep_frame() -> Function {
    let mut it = case();
    let array = it.ty(term::array(ty::u8(), 100_000));
    let (at, seven) = (it.variable(ty::raw()), constant(ty::u8(), 7));
    let (byte, nothing) = (it.variable(ty::u64()), it.variable(ty::unit()));
    let inner = [
        statement::store(place(copy(at), ty::u8(), &[]), seven),
        statement::call(byte, function(import("first_byte"), &[]), &[copy(at)]),
        statement::call(nothing, function(import("report"), &[]), &[copy(byte)]),
    ];
    it.add(statement::with_storage(at, array, &inner));
    it.done()
}

/// A coroutine goes on from the first label that has the number in its state. If it has none, that aborts.
fn labels(cases: &mut Cases) {
    let mut it = Builder::new(&[ty::raw()], ty::u64());
    let (tag, at) = (it.variable(ty::u32()), it.variable(ty::raw()));
    let nothing = it.variable(ty::unit());
    it.function.resume = Some((place(copy(0), ty::u32(), &[]), tag, 6));
    // Each reports its number, and then a digit that tells it from another with that number.
    let part = |number: u32, reported: u64| {
        [
            statement::label(number),
            statement::call(
                nothing,
                function(import("report"), &[]),
                &[u64_of(reported)],
            ),
            statement::give(u64_of(0)),
        ]
    };
    let never = [constant(ty::boolean(), 0)];
    for each in part(0, 10) {
        it.add(each);
    }
    it.add(statement::cond(
        never[0].clone(),
        &[statement::block(&part(2, 20))],
        &part(4, 40),
    ));
    it.add(statement::with_storage(at, ty::u64(), &part(3, 30)));
    it.add(statement::repeat(&part(5, 50)));
    for each in part(2, 21) {
        it.add(each);
    }
    for each in part(6, 60) {
        it.add(each);
    }
    let coroutine = cases.own.function("labelled", it.give(u64_of(0)));
    // This one counts as many as there can be, and has the first. The official compiler takes such a coroutine too:
    // `a_coroutine_may_have_many_labels` in `compiler/backend/codegen/tests/src/errors.rt`.
    let mut it = Builder::new(&[ty::raw()], ty::u64());
    let tag = it.variable(ty::u32());
    it.function.resume = Some((place(copy(0), ty::u32(), &[]), tag, u32::MAX));
    it.add(statement::label(0)).report(u64_of(1));
    let sparse = cases.own.function("sparse", it.give(u64_of(0)));
    let mut add = |name, expected, coroutine: u64, states: &[u64]| {
        let mut it = case();
        let state = it.variable(ty::raw());
        for number in states {
            let own = place(copy(state), ty::u32(), &[]);
            let result = it.variable(ty::u64());
            it.add(statement::with_storage(
                state,
                ty::u32(),
                &[
                    statement::store(own, constant(ty::u32(), *number)),
                    statement::call(result, function(coroutine, &[]), &[copy(state)]),
                ],
            ));
        }
        cases.add(name, expected, it.done());
    };
    add("labels", " 10 20 40 50 exit 0", coroutine, &[0, 2, 4, 5]);
    add("label_that_is_missing", " exit 200", coroutine, &[1]);
    add("label_in_storage", " exit 200", coroutine, &[3]);
    add("label_past_the_count", " exit 200", coroutine, &[6]);
    add("label_of_very_many", " 1 exit 200", sparse, &[0, 1]);
}

/// Hides a variable after a call of itself. If LLVM saw that nothing uses the variable, it would make this a loop.
fn endless_recursion(cases: &mut Cases) {
    let mut it = Builder::new(&[], ty::unit());
    let (at, hidden) = (it.variable(ty::raw()), it.variable(ty::raw()));
    let nothing = it.variable(ty::unit());
    let hide = rvalue::intrinsic(intrinsic::black_box(ty::raw()), &[copy(at)]);
    it.add(statement::with_storage(
        at,
        ty::u64(),
        &[
            statement::call(nothing, function(id("cases::endless"), &[]), &[]),
            statement::assign(hidden, hide),
        ],
    ));
    let endless = cases.own.function("endless", it.give(unit()));
    let mut it = case();
    it.call(ty::unit(), function(endless, &[]), &[]);
    // SIGTRAP is 5.
    cases.add_run("endless_recursion", "stack", " 0 signal 5", it.done());
}

/// The crate `cases`, with every case.
pub fn all_cases() -> Cases {
    let mut cases = Cases {
        own: crate_with_harness("cases"),
        functions: Vec::new(),
        all: Vec::new(),
    };
    for add in [
        limits,
        arithmetic,
        nans,
        floats_with_and_without_bits,
        data,
        layouts,
        ends_of_ranges,
        many_variants,
        statics,
        tables,
        incomplete_tables,
        structs_to_c,
        calls_from_c,
        impl_constants,
        constants_of_a_dyn,
        one_trait_for_several_dyns,
        one_trait_with_other_arguments,
        many_bytes,
        control,
        labels,
        endless_recursion,
        atomics,
        atomics_on_bools,
        names,
        vectors,
        lanes_at_variable_places,
    ] {
        add(&mut cases);
    }
    cases.add("deep_frame", " 7 exit 0", deep_frame());
    // SIGTRAP is 5. No byte below the guard changed, and nothing was reported.
    cases.add_run("stack_probe", "stack", " 0 signal 5", deep_frame());
    let main = choosing(&cases.functions);
    cases.own.function("main", main);
    cases
}
