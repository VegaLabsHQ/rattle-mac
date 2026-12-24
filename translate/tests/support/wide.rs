//! A program with every operation that is translated, on every type that it takes. Nothing calls these
//! functions. They only have to be code that a compiler accepts.

use super::bodies::Crate;
use super::build::Builder;
use super::encode::{
    Code, constant, copy, function, initial, intrinsic, mask, node, place, rvalue, statement, term,
    ty, vector,
};

/// A type, and how many bits it has.
type Sized = (fn() -> Code, u32);

const INTEGERS: [Sized; 10] = [
    (ty::u8, 8),
    (ty::u16, 16),
    (ty::u32, 32),
    (ty::u64, 64),
    (ty::u128, 128),
    (ty::i8, 8),
    (ty::i16, 16),
    (ty::i32, 32),
    (ty::i64, 64),
    (ty::i128, 128),
];
const FLOATS: [Sized; 2] = [(ty::f32, 32), (ty::f64, 64)];

/// Adding, subtracting and multiplying in each mode, dividing in each, then the smaller and the larger, and what
/// works on bits.
const OF_INTEGERS: [&[u8]; 24] = [
    &[0, 0],
    &[0, 1],
    &[0, 2],
    &[1, 0],
    &[1, 1],
    &[1, 2],
    &[2, 0],
    &[2, 1],
    &[2, 2],
    &[3, 0],
    &[3, 1],
    &[3, 2],
    &[4, 0],
    &[4, 1],
    &[4, 2],
    &[5, 0],
    &[6, 0],
    &[10],
    &[11],
    &[12],
    &[13],
    &[18],
    &[19],
    &[20],
];
/// Shifts, strict and wrapping, and rotations. The amount is a `u32`.
const SHIFTS: [&[u8]; 6] = [&[14, 0], &[14, 1], &[15, 0], &[15, 1], &[16], &[17]];
const COMPARISONS: [&[u8]; 6] = [&[21], &[22], &[23], &[24], &[25], &[26]];
const THREE_WAY: &[u8] = &[27];
const OF_FLOATS: [&[u8]; 10] = [
    &[0, 0],
    &[1, 0],
    &[2, 0],
    &[3, 0],
    &[4, 0],
    &[5, 0],
    &[6, 0],
    &[7, 0],
    &[8, 0],
    &[9],
];
/// Negation, `not`, absolute values, counts of bits, and bytes and bits in the other order.
const UNARY_OF_INTEGERS: [&[u8]; 8] = [&[0], &[1], &[2, 1], &[2, 2], &[3], &[4], &[5], &[7]];
const UNARY_OF_FLOATS: [&[u8]; 9] = [
    &[0],
    &[2, 0],
    &[9],
    &[10, 0],
    &[11, 0, 0],
    &[11, 0, 1],
    &[11, 0, 2],
    &[11, 0, 3],
    &[11, 0, 4],
];
const SWAP_BYTES: &[u8] = &[6];
const IS_NAN: &[u8] = &[8];

fn code(bytes: &[u8]) -> Code {
    Code(bytes.to_vec())
}

struct Wide {
    own: Crate,
    all: Vec<u64>,
}

impl Wide {
    /// Adds a function that computes this from its parameters.
    fn add(&mut self, parameters: &[Code], result: Code, value: Code) {
        self.add_with(parameters, result.clone(), |it| it.set(result, value));
    }

    fn add_with(
        &mut self,
        parameters: &[Code],
        result: Code,
        make: impl FnOnce(&mut Builder) -> Code,
    ) {
        let mut it = Builder::new(parameters, result);
        let value = make(&mut it);
        self.finish(it, value);
    }

    fn finish(&mut self, it: Builder, value: Code) {
        let name = format!("function{}", self.all.len());
        self.all.push(self.own.function(&name, it.give(value)));
    }

    /// Adds a function that computes this in each lane of its parameters, which are all vectors.
    fn add_lanes(&mut self, lanes: u32, parameters: &[Code], result: Code, value: Code) {
        let mut it = Builder::new(&[], Code::default());
        let vectors: Vec<Code> = parameters
            .iter()
            .map(|lane| it.ty(term::simd(lane.clone(), lanes)))
            .collect();
        let result = it.ty(term::simd(result, lanes));
        it.function.parameters = vectors;
        it.function.result = result.clone();
        let value = it.set_vector(result, vector::each_lane(value));
        self.finish(it, value);
    }

    /// Adds one for scalars, and one for each vector of up to 512 bits.
    fn add_both(&mut self, parameters: &[Code], widest: u32, result: Code, value: Code) {
        self.add(parameters, result.clone(), value.clone());
        for lanes in [2, 4, 8, 16, 32, 64] {
            if lanes * widest <= 512 {
                self.add_lanes(lanes, parameters, result.clone(), value.clone());
            }
        }
    }
}

fn operators(wide: &mut Wide) {
    let two = |own: fn() -> Code| [own(), own()];
    let binary = |op: &[u8], own: fn() -> Code| rvalue::binary(code(op), own(), copy(0), copy(1));
    for (own, bits) in INTEGERS {
        for op in OF_INTEGERS {
            wide.add_both(&two(own), bits, own(), binary(op, own));
        }
        for op in SHIFTS {
            wide.add_both(&[own(), ty::u32()], bits.max(32), own(), binary(op, own));
        }
        for op in COMPARISONS {
            wide.add_both(&two(own), bits, ty::boolean(), binary(op, own));
        }
        wide.add_both(&two(own), bits, ty::i8(), binary(THREE_WAY, own));
        for op in UNARY_OF_INTEGERS.into_iter().chain([SWAP_BYTES]) {
            wide.add_both(
                &[own()],
                bits,
                own(),
                rvalue::unary(code(op), own(), copy(0)),
            );
        }
    }
    for (own, bits) in FLOATS {
        for op in OF_FLOATS {
            wide.add_both(&two(own), bits, own(), binary(op, own));
        }
        for op in COMPARISONS {
            wide.add_both(&two(own), bits, ty::boolean(), binary(op, own));
        }
        for op in UNARY_OF_FLOATS {
            wide.add_both(
                &[own()],
                bits,
                own(),
                rvalue::unary(code(op), own(), copy(0)),
            );
        }
        let is_nan = rvalue::unary(code(IS_NAN), own(), copy(0));
        wide.add_both(&[own()], bits, ty::boolean(), is_nan);
        let mul_add = node(3, &[&0u8, &own(), &copy(0), &copy(1), &copy(2)]);
        wide.add_both(&[own(), own(), own()], bits, own(), mul_add);
    }
    for own in [ty::boolean as fn() -> Code, ty::raw, ty::non_null] {
        for op in COMPARISONS {
            wide.add(&two(own), ty::boolean(), binary(op, own));
        }
    }
    for op in [&[10], &[11], &[12], &[13]] {
        wide.add_both(&two(ty::boolean), 8, ty::boolean(), binary(op, ty::boolean));
    }
    wide.add_both(
        &[ty::boolean()],
        8,
        ty::boolean(),
        rvalue::unary(code(&[1]), ty::boolean(), copy(0)),
    );
}

fn casts(wide: &mut Wide) {
    let all = [&INTEGERS[..], &FLOATS[..]].concat();
    for (from, from_bits) in &all {
        for (to, to_bits) in &all {
            let widest = *from_bits.max(to_bits);
            for cast in [
                rvalue::cast,
                rvalue::truncating_cast,
                rvalue::saturating_cast,
            ] {
                wide.add_both(&[from()], widest, to(), cast(from(), to(), copy(0)));
            }
            // The same bits, as another type.
            if from_bits == to_bits {
                wide.add_both(
                    &[from()],
                    widest,
                    to(),
                    node(7, &[&from(), &to(), &copy(0)]),
                );
            }
        }
        wide.add_both(
            &[ty::boolean()],
            *from_bits,
            from(),
            rvalue::cast(ty::boolean(), from(), copy(0)),
        );
    }
    for (from, to) in [
        (ty::f32 as fn() -> Code, ty::f64 as fn() -> Code),
        (ty::f64, ty::f32),
    ] {
        wide.add_both(
            &[from()],
            64,
            to(),
            node(8, &[&0u8, &from(), &to(), &copy(0)]),
        );
    }
    for (from, to) in [
        (ty::raw as fn() -> Code, ty::non_null as fn() -> Code),
        (ty::non_null, ty::raw),
    ] {
        wide.add(&[from()], to(), rvalue::cast(from(), to(), copy(0)));
    }
}

fn intrinsics(wide: &mut Wide) {
    for (own, bits) in INTEGERS {
        // Two results, of which the second may tell that the first wrapped.
        for (op, last, operands) in [
            (0u8, ty::boolean(), 2),
            (0, ty::boolean(), 3),
            (1, ty::boolean(), 2),
            (1, ty::boolean(), 3),
            (2, ty::boolean(), 2),
        ] {
            let pair =
                wide.own
                    .structure(&format!("Pair{}", wide.all.len()), 0, &[], &[own(), last]);
            let mut it = Builder::new(&[own(), own(), ty::boolean()], Code::default());
            let pair = it.ty(term::named(pair, &[]));
            it.function.result = pair.clone();
            let operands: Vec<Code> = (0..operands).map(copy).collect();
            let value = it.set(
                pair.clone(),
                rvalue::intrinsic(node(0, &[&op, &pair]), &operands),
            );
            wide.finish(it, value);
        }
        if bits < 128 {
            // A widening product, with nothing, one or two numbers to add. The next is without carries.
            for (op, operands) in [(3u8, 2), (3, 3), (3, 4), (4, 2)] {
                let fields = [own(), own()];
                let pair = wide
                    .own
                    .structure(&format!("Pair{}", wide.all.len()), 0, &[], &fields);
                let mut it = Builder::new(&[own(), own(), own(), own()], Code::default());
                let pair = it.ty(term::named(pair, &[]));
                it.function.result = pair.clone();
                let operands: Vec<Code> = (0..operands).map(copy).collect();
                let value = it.set(
                    pair.clone(),
                    rvalue::intrinsic(node(0, &[&op, &pair]), &operands),
                );
                wide.finish(it, value);
            }
        }
        for funnel in [1, 2] {
            let operands = [copy(0), copy(1), copy(2)];
            let value = rvalue::intrinsic(node(funnel, &[]), &operands);
            wide.add_both(&[own(), own(), ty::u32()], bits.max(32), own(), value);
        }
        for order in [0u8, 1] {
            let changes: &[&[u8]] = &[
                &[0, 1],
                &[1, 1],
                &[10],
                &[11],
                &[12],
                &[13],
                &[5, 0],
                &[6, 0],
            ];
            for op in changes {
                let value = rvalue::intrinsic(
                    intrinsic::fetch(code(op), order, own()),
                    &[copy(0), copy(1)],
                );
                wide.add(&[ty::raw(), own()], own(), value);
            }
        }
    }
    for op in [&[10], &[11], &[12], &[13]] {
        let name = intrinsic::fetch(code(op), 1, ty::boolean());
        let value = rvalue::intrinsic(name, &[copy(0), copy(1)]);
        wide.add(&[ty::raw(), ty::boolean()], ty::boolean(), value);
    }
    let pointers = [ty::boolean as fn() -> Code, ty::raw, ty::non_null];
    for own in INTEGERS.map(|it| it.0).into_iter().chain(pointers) {
        for order in [0u8, 1] {
            let load = rvalue::intrinsic(intrinsic::atomic_load(order, own()), &[copy(0)]);
            wide.add(&[ty::raw()], own(), load);
            let store =
                rvalue::intrinsic(intrinsic::atomic_store(order, own()), &[copy(0), copy(1)]);
            wide.add(&[ty::raw(), own()], ty::unit(), store);
            let swap = rvalue::intrinsic(intrinsic::swap(order, own()), &[copy(0), copy(1)]);
            wide.add(&[ty::raw(), own()], own(), swap);
            let operands = [copy(0), copy(1), copy(2)];
            let exchange = rvalue::intrinsic(intrinsic::compare_exchange(order, own()), &operands);
            wide.add(&[ty::raw(), own(), own()], own(), exchange);
        }
        let select = rvalue::intrinsic(node(3, &[&own()]), &[copy(0), copy(1), copy(2)]);
        wide.add(&[ty::boolean(), own(), own()], own(), select);
    }

    let (raw, number) = (ty::raw, ty::usize);
    let of = |tag: u8, count: u32| {
        rvalue::intrinsic(node(tag, &[]), &(0..count).map(copy).collect::<Vec<Code>>())
    };
    wide.add(&[raw()], ty::unit(), of(7, 1)); // Prefetching.
    wide.add(&[], ty::unit(), of(8, 0)); // A pause in a loop.
    wide.add_both(&[raw(), ty::isize()], 64, raw(), of(9, 2)); // An offset.
    wide.add(&[raw(), raw()], ty::isize(), of(10, 2)); // A distance.
    wide.add_both(&[raw()], 64, number(), of(11, 1)); // An address,
    wide.add_both(&[raw(), number()], 64, raw(), of(12, 2)); // another,
    wide.add_both(&[raw()], 64, number(), of(13, 1)); // one that is exposed,
    wide.add_both(&[number()], 64, raw(), of(14, 1)); // and a pointer from that.
    wide.add(&[number()], raw(), of(15, 1)); // Pages,
    wide.add(&[raw(), number()], ty::unit(), of(16, 2)); // which end,
    wide.add(&[raw(), number(), number()], raw(), of(27, 3)); // or grow.
    wide.add(&[], ty::unit(), of(22, 0)); // A fence.
    wide.add(&[raw(), raw(), number()], ty::boolean(), of(23, 3)); // A thread.
    wide.add(&[raw(), ty::u32()], ty::unit(), of(24, 2)); // Waiting,
    wide.add(&[raw(), ty::u32(), ty::u64()], ty::unit(), of(24, 3)); // for so long,
    wide.add(&[raw()], ty::unit(), of(25, 1)); // and waking all,
    wide.add(&[raw(), ty::u32()], ty::unit(), of(25, 2)); // or so many.
    let operands = [copy(0), copy(1), copy(2)];
    let read = rvalue::intrinsic(intrinsic::system_call("read"), &operands);
    wide.add(&[ty::i32(), raw(), number()], ty::isize(), read);

    // Copying and filling memory, and comparing it.
    for (op, second, result) in [
        (0u8, raw(), ty::unit()),
        (1, raw(), ty::unit()),
        (2, ty::u8(), ty::unit()),
        (3, raw(), ty::i8()),
    ] {
        wide.add_with(&[raw(), second, number()], result.clone(), |it| {
            let target = it.variable(result);
            it.add(node(3, &[&target, &op, &[copy(0), copy(1), copy(2)]]));
            copy(target)
        });
    }
}

fn vectors(wide: &mut Wide) {
    for (lane, bits, lanes) in [
        (ty::u8 as fn() -> Code, 8, 16u32),
        (ty::i16, 16, 8),
        (ty::u32, 32, 4),
        (ty::i64, 64, 2),
        (ty::f32, 32, 8),
        (ty::u8, 8, 64),
    ] {
        let mut add = |parameters: &dyn Fn(&Code, &Code) -> Vec<Code>,
                       result: &dyn Fn(&Code, &Code) -> Code,
                       op: Code| {
            let mut it = Builder::new(&[], Code::default());
            let own = it.ty(term::simd(lane(), lanes));
            let bools = it.ty(term::simd(ty::boolean(), lanes));
            it.function.parameters = parameters(&own, &bools);
            it.function.result = result(&own, &bools);
            let value = it.set_vector(it.function.result.clone(), op);
            wide.finish(it, value);
        };
        let same = |own: &Code, _: &Code| own.clone();
        let bools = |_: &Code, bools: &Code| bools.clone();
        let select = |mask: Code| node(3, &[&mask, &copy(1), &copy(2)]);
        // A mask of whole lanes, of their first bits, and of the bits of a number.
        add(
            &|own, bools| vec![bools.clone(), own.clone(), own.clone()],
            &same,
            select(node(0, &[&copy(0)])),
        );
        if lane().0[0] == 6 {
            add(
                &|own, _| vec![own.clone(), own.clone(), own.clone()],
                &same,
                select(node(1, &[&copy(0)])),
            );
            add(
                &|own, _| vec![own.clone()],
                &|_, _| ty::u64(),
                node(11, &[&copy(0)]),
            );
            let less = rvalue::binary(code(&[23]), lane(), copy(0), copy(1));
            add(
                &|own, _| vec![own.clone(), own.clone()],
                &same,
                node(1, &[&less]),
            );
            add(&|_, _| vec![], &same, node(2, &[]));
        }
        add(
            &|own, _| vec![ty::u64(), own.clone(), own.clone()],
            &same,
            select(node(2, &[&copy(0)])),
        );
        add(
            &|_, _| vec![ty::u64()],
            &bools,
            node(10, &[&node(2, &[&copy(0)])]),
        );
        add(
            &|_, bools| vec![bools.clone()],
            &|_, _| ty::u64(),
            node(11, &[&copy(0)]),
        );
        // A lane, another in its place, and lanes in another order.
        add(
            &|own, _| vec![own.clone(), ty::u32()],
            &|_, _| lane(),
            node(5, &[&copy(0), &copy(1)]),
        );
        add(
            &|own, _| vec![own.clone(), ty::u32(), lane()],
            &same,
            node(6, &[&copy(0), &copy(1), &copy(2)]),
        );
        let order: Vec<u32> = (0..lanes).map(|at| (at * 3) % (2 * lanes)).collect();
        add(
            &|own, _| vec![own.clone(), own.clone()],
            &same,
            node(7, &[&copy(0), &copy(1), &order]),
        );
        if lane().0[0] == 6 {
            for block in [None, Some(lanes / 2)] {
                add(
                    &|own, _| vec![own.clone(), own.clone()],
                    &same,
                    vector::swizzle_in(block, copy(0), copy(1)),
                );
            }
            add(
                &|own, _| vec![own.clone(), own.clone(), own.clone()],
                &same,
                vector::shuffle_by(copy(0), copy(1), copy(2)),
            );
        }
        // Memory where a number of the first lanes are, or where the pointers of a number's bits point.
        let first = mask::first_lanes(copy(0));
        add(
            &|own, _| vec![ty::u8(), ty::raw(), own.clone()],
            &same,
            vector::masked_load(first.clone(), copy(1), copy(2)),
        );
        add(
            &|own, _| vec![ty::i128(), ty::raw(), own.clone()],
            &|_, _| ty::unit(),
            vector::masked_store(first, copy(1), copy(2)),
        );
        add(
            &|own, _| vec![lane(), own.clone()],
            &|_, _| lane(),
            vector::fold(code(&[0, 1]), copy(0), copy(1)),
        );

        for is_load in [true, false] {
            let mut it = Builder::new(&[], Code::default());
            let own = it.ty(term::simd(lane(), lanes));
            let pointers = it.ty(term::simd(ty::raw(), lanes));
            it.function.parameters = vec![ty::u64(), pointers, own.clone()];
            let bits = mask::set_bits(copy(0));
            let (result, op) = if is_load {
                (own, vector::gather(bits, copy(1), copy(2)))
            } else {
                (ty::unit(), vector::scatter(bits, copy(1), copy(2)))
            };
            it.function.result = result.clone();
            let value = it.set_vector(result, op);
            wide.finish(it, value);
        }

        // To an array and back, and as a vector of bytes.
        let (array, bytes) = (
            term::array(lane(), u64::from(lanes)),
            term::simd(ty::u8(), lanes * bits / 8),
        );
        for (tag, from, to) in [(12, 1, 0), (13, 0, 1), (14, 0, 2)] {
            let mut it = Builder::new(&[], Code::default());
            let own =
                [term::simd(lane(), lanes), array.clone(), bytes.clone()].map(|term| it.ty(term));
            it.function.parameters = vec![own[from].clone()];
            it.function.result = own[to].clone();
            let value = it.set_vector(own[to].clone(), node(tag, &[&copy(0)]));
            wide.finish(it, value);
        }
    }
    let [four, eight, sixteen] = [4, 8, 16].map(|count| term::simd(ty::u32(), count));
    for (takes, gives, op) in [
        (
            [eight.clone(), four.clone()],
            eight,
            vector::sha256_rounds(copy(0), copy(1)),
        ),
        (
            [sixteen, four.clone()],
            four,
            vector::sha256_schedule(copy(0)),
        ),
    ] {
        let mut it = Builder::new(&[], Code::default());
        it.function.parameters = takes.map(|term| it.ty(term)).to_vec();
        it.function.result = it.ty(gives);
        let value = it.set_vector(it.function.result.clone(), op);
        wide.finish(it, value);
    }
}

/// Values of every shape, which are passed, returned, stored and seen as another type.
fn shapes(wide: &mut Wide) {
    let option = wide.own.id("Option");
    let variants = [vec![], vec![ty::term(0)]];
    wide.own
        .ty("Option", 1, &[], &variants, super::bodies::Repr::default());
    let arrays: Vec<Code> = [1, 3, 4, 5, 8, 9, 15, 16, 17, 32, 33, 1000]
        .map(|n| term::array(ty::u8(), n))
        .to_vec();
    let mixed = wide.own.structure(
        "Mixed",
        0,
        &[],
        &[ty::u8(), ty::f64(), ty::u16(), ty::raw()],
    );
    let floats = wide
        .own
        .structure("Floats", 0, &[], &[ty::f32(), ty::f32(), ty::f32()]);
    let empty = wide.own.structure("Empty", 0, &[], &[]);
    let structs = [mixed, floats, empty].map(|id| term::named(id, &[]));
    let scalars = [
        ty::u8(),
        ty::u128(),
        ty::f32(),
        ty::non_null(),
        ty::unit(),
        ty::boolean(),
    ]
    .map(term::of);
    let vectors = [term::simd(ty::f32(), 4), term::simd(ty::u8(), 64)];
    for shape in arrays
        .into_iter()
        .chain(structs)
        .chain(scalars)
        .chain(vectors)
    {
        for wrapping in 0..3 {
            let mut it = Builder::new(&[], Code::default());
            let mut own = it.term(shape.clone());
            own = match wrapping {
                0 => own,
                1 => it.term(term::uninit(ty::term(own))),
                _ => it.term(term::named(option, &[own])),
            };
            let own = ty::term(own);
            it.function.parameters = vec![own.clone(), ty::raw(), own.clone()];
            it.function.result = own.clone();
            it.add(statement::store(place(copy(1), own.clone(), &[]), copy(2)));
            let itself = wide.own.id(&format!("function{}", wide.all.len()));
            let value = it.call(
                own.clone(),
                function(itself, &[]),
                &[copy(0), copy(1), copy(2)],
            );
            let unaligned = [node(3, &[])];
            let stored = it.set(
                own.clone(),
                rvalue::load(place(copy(1), own.clone(), &unaligned)),
            );
            it.add(statement::store(
                place(copy(1), own.clone(), &unaligned),
                stored,
            ));
            let extent = it.set(ty::usize(), rvalue::align_of(own.clone()));
            let bytes = it.set(
                ty::usize(),
                rvalue::intrinsic(intrinsic::black_box(ty::usize()), &[extent]),
            );
            it.set(
                ty::boolean(),
                rvalue::binary(code(&[21]), ty::usize(), bytes, constant(ty::usize(), 1)),
            );
            wide.finish(it, value);
        }
    }
    // A value's bytes, as those of another type of the same size.
    for (from, to) in [
        (term::array(ty::u8(), 8), term::of(ty::f64())),
        (term::of(ty::u64()), term::of(ty::raw())),
        (term::simd(ty::u32(), 4), term::array(ty::u64(), 2)),
        (term::of(ty::u32()), term::of(ty::f32())),
    ] {
        let mut it = Builder::new(&[], Code::default());
        let own = [from, to].map(|term| it.ty(term));
        it.function.parameters = vec![own[0].clone()];
        it.function.result = own[1].clone();
        let value = rvalue::intrinsic(node(6, &[&own[0], &own[1]]), &[copy(0)]);
        let value = it.set(own[1].clone(), value);
        wide.finish(it, value);
    }
}

/// Many of each kind of item that a module lists, so that lists whose order is by chance differ.
fn variables(wide: &mut Wide) {
    for number in 0..40 {
        let zero = initial::scalar(ty::u64(), number);
        let own = &mut wide.own;
        let shared = own.statics(&format!("SHARED{number}"), &[], ty::u64(), zero, true);
        let local = own.thread_local(&format!("LOCAL{number}"), &[], ty::u64());
        wide.add(&[], ty::raw(), rvalue::static_pointer(shared));
        wide.add(&[], ty::raw(), rvalue::thread_local_pointer(local));
    }
}

/// The crate `wide`, and how many functions it has.
pub fn crate_of_all() -> (Crate, usize) {
    let mut wide = Wide {
        own: Crate::new("wide"),
        all: Vec::new(),
    };
    for add in [operators, casts, intrinsics, vectors, shapes, variables] {
        add(&mut wide);
    }
    let mut main = Builder::new(&[], ty::u8());
    let pointer = main.variable(ty::non_null());
    for id in &wide.all {
        main.add(statement::assign(
            pointer,
            rvalue::function_pointer(function(*id, &[])),
        ));
    }
    wide.own.function("main", main.done());
    (wide.own, wide.all.len())
}
