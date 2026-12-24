//! Operators on the bits of integers, and those on addresses, against the definitions of the official semantics.
//! Each is tried on every type and number of lanes that it takes.

mod reference;
mod support;

use reference::{bits, lane, set_lane};
use support::batch::{Batch, Random, Record};
use support::bodies::Repr;
use support::encode::{Code, binary, intrinsic, rvalue, term, vector};
use support::shapes::{I8, INTEGERS, ISIZE, RAW, Scalar, Shape, U64, edges, pairs, shapes};

/// Computes this from the operands, in each lane if the result has some.
fn compute(record: &mut Record, result: Shape, value: Code) {
    let own = result.ty(&mut record.it);
    let value = match result.count {
        None => record.it.set(own.clone(), value),
        Some(_) => record.it.set_vector(own.clone(), vector::each_lane(value)),
    };
    record.result(own, result.size(), value);
}

/// Reads operands of these shapes.
fn operands<const N: usize>(record: &mut Record, shapes: [Shape; N]) -> [Code; N] {
    shapes.map(|shape| {
        let own = shape.ty(&mut record.it);
        record.operand(own, shape.size())
    })
}

/// Adds a binary operator on every shape of a type. The reference gets the bits of both operands.
fn operator(
    batch: &mut Batch,
    name: &str,
    (op, of, to): (Code, Scalar, Scalar),
    expect: impl Fn(u128, u128) -> u128 + Copy + Sync + 'static,
) {
    for shape in shapes(of) {
        let mut record = Record::new();
        let [a, b] = operands(&mut record, [shape, shape]);
        let result = Shape { lane: to, ..shape };
        compute(
            &mut record,
            result,
            rvalue::binary(op.clone(), (of.ty)(), a, b),
        );
        let (chosen, fill) = pairs(of.width, shape.lanes());
        let expect = move |own: &[u8], results: &mut [u8]| {
            let (left, right) = own.split_at(shape.size());
            for number in 0..shape.lanes() {
                let [a, b] = [left, right].map(|side| lane(side, of.width, number));
                set_lane(results, to.width, number, expect(a, b));
            }
        };
        let name = format!("{name} of {}", shape.name());
        batch.add(name, record, chosen, fill, Box::new(expect));
    }
}

fn operators(batch: &mut Batch) {
    for of in INTEGERS {
        let width = of.width;
        operator(
            batch,
            "bit_deposit",
            (binary::bit_deposit(), of, of),
            move |a, b| bits::deposited(width, a, b),
        );
        operator(
            batch,
            "bit_extract",
            (binary::bit_extract(), of, of),
            move |a, b| bits::extracted(width, a, b),
        );
        operator(
            batch,
            "carryless_mul",
            (binary::carryless_mul(), of, of),
            move |a, b| bits::carryless_product(width, a, b).0,
        );
    }
    for of in INTEGERS.into_iter().chain([RAW]) {
        operator(
            batch,
            "three_way",
            (binary::three_way(), of, I8),
            move |a, b| bits::ordering(of.is_signed, of.width, a, b),
        );
    }
}

/// Both halves of a carryless product.
fn widening(batch: &mut Batch) {
    for of in INTEGERS {
        // The low half has no sign.
        let low = INTEGERS
            .into_iter()
            .find(|it| it.width == of.width)
            .unwrap();
        let fields = vec![(low.ty)(), (of.ty)()];
        let name = format!("Halves_{}", of.name);
        let pair = batch.own.ty(&name, 0, &[], &[fields], Repr::default());
        let mut record = Record::new();
        let shape = Shape {
            lane: of,
            count: None,
        };
        let operands = operands(&mut record, [shape, shape]);
        let pair = record.it.ty(term::named(pair, &[]));
        let value = rvalue::intrinsic(intrinsic::widening_carryless_mul(pair.clone()), &operands);
        let value = record.it.set(pair, value);
        for (index, half) in [low, of].into_iter().enumerate() {
            let own = rvalue::extract(value.clone(), 0, index as u32);
            let own = record.it.set((half.ty)(), own);
            record.result((half.ty)(), half.size(), own);
        }
        let (chosen, fill) = pairs(of.width, 1);
        let expect = move |own: &[u8], results: &mut [u8]| {
            let [a, b] = [0, 1].map(|number| lane(own, of.width, number));
            let (low, high) = bits::carryless_product(of.width, a, b);
            set_lane(results, of.width, 0, low);
            set_lane(results, of.width, 1, high);
        };
        let name = format!("widening_carryless_mul of {}", of.name);
        batch.add(name, record, chosen, fill, Box::new(expect));
    }
}

/// Funnel shifts by every amount that is less than the width. The amount has another type than the numbers.
fn funnels(batch: &mut Batch) {
    for (number, of) in INTEGERS.into_iter().enumerate() {
        for (shape, is_left) in shapes(of).flat_map(|shape| [(shape, true), (shape, false)]) {
            let by = Shape {
                lane: INTEGERS[(number + shape.lanes()) % INTEGERS.len()],
                ..shape
            };
            let mut record = Record::new();
            let all = operands(&mut record, [shape, shape, by]);
            let (name, op) = if is_left {
                ("funnel_shl", intrinsic::funnel_shl())
            } else {
                ("funnel_shr", intrinsic::funnel_shr())
            };
            compute(&mut record, shape, rvalue::intrinsic(op, &all));
            let numbers = 2 * shape.size();
            let (chosen, fill) = pairs(of.width, shape.lanes());
            // The amounts go up from one record to the next, and from one lane to the next.
            let fill_all = move |random: &mut Random, record: usize, own: &mut [u8]| {
                let (both, amounts) = own.split_at_mut(numbers);
                fill(random, record, both);
                for number in 0..shape.lanes() {
                    let amount = (record + number) as u128 % u128::from(of.width);
                    set_lane(amounts, by.lane.width, number, amount);
                }
            };
            let expect = move |own: &[u8], results: &mut [u8]| {
                let (high, rest) = own.split_at(shape.size());
                let (low, amounts) = rest.split_at(shape.size());
                for number in 0..shape.lanes() {
                    let [high, low] = [high, low].map(|side| lane(side, of.width, number));
                    let amount = lane(amounts, by.lane.width, number) as u32;
                    let value = bits::funnel(of.width, is_left, high, low, amount);
                    set_lane(results, of.width, number, value);
                }
            };
            let name = format!("{name} of {} by {}", shape.name(), by.name());
            batch.add(name, record, chosen, Box::new(fill_all), Box::new(expect));
        }
    }
}

/// The operations on addresses. The first operand of those with two may be one address for all lanes.
fn addresses(batch: &mut Batch) {
    type Two = (&'static str, fn() -> Code, Scalar, fn(u64, u64) -> u64);
    let two: [Two; 2] = [
        ("offset", intrinsic::offset, ISIZE, u64::wrapping_add),
        ("with_addr", intrinsic::with_addr, U64, |_, address| address),
    ];
    for (name, op, by, expect) in two {
        for (shape, is_one) in shapes(RAW).flat_map(|shape| [(shape, false), (shape, true)]) {
            let first = Shape {
                count: shape.count.filter(|_| !is_one),
                ..shape
            };
            let mut record = Record::new();
            let all = operands(&mut record, [first, Shape { lane: by, ..shape }]);
            compute(&mut record, shape, rvalue::intrinsic(op(), &all));
            let lanes = shape.lanes();
            let (chosen, fill) = pairs(64, lanes);
            let fill_all = move |random: &mut Random, record: usize, own: &mut [u8]| {
                let mut both = vec![0; lanes * 16];
                fill(random, record, &mut both);
                own.copy_from_slice(&both[both.len() - own.len()..]);
            };
            let expect = move |own: &[u8], results: &mut [u8]| {
                let (pointers, numbers) = own.split_at(first.size());
                for number in 0..lanes {
                    let pointer = lane(pointers, 64, if is_one { 0 } else { number }) as u64;
                    let value = expect(pointer, lane(numbers, 64, number) as u64);
                    set_lane(results, 64, number, u128::from(value));
                }
            };
            let kind = if is_one { " from one" } else { "" };
            let name = format!("{name} of {}{kind}", shape.name());
            batch.add(name, record, chosen, Box::new(fill_all), Box::new(expect));
        }
    }
    let same = [
        ("addr", intrinsic::addr as fn() -> Code, RAW, U64),
        ("expose_provenance", intrinsic::expose_provenance, RAW, U64),
        (
            "with_exposed_provenance",
            intrinsic::with_exposed_provenance,
            U64,
            RAW,
        ),
    ];
    for (name, op, from, to) in same {
        for shape in shapes(from) {
            let mut record = Record::new();
            let all = operands(&mut record, [shape]);
            let result = Shape { lane: to, ..shape };
            compute(&mut record, result, rvalue::intrinsic(op(), &all));
            let numbers = edges(64);
            let chosen = numbers.len();
            let fill = move |random: &mut Random, record: usize, own: &mut [u8]| {
                for number in 0..shape.lanes() {
                    let value = match numbers.get(record) {
                        Some(_) => numbers[(record + number) % chosen],
                        None => random.bits(64),
                    };
                    set_lane(own, 64, number, value);
                }
            };
            let expect = |own: &[u8], results: &mut [u8]| results.copy_from_slice(own);
            let name = format!("{name} of {}", shape.name());
            batch.add(name, record, chosen, Box::new(fill), Box::new(expect));
        }
    }
}

#[test]
fn every_operator_gives_what_its_definition_says() {
    let mut batch = Batch::new();
    operators(&mut batch);
    widening(&mut batch);
    funnels(&mut batch);
    addresses(&mut batch);
    batch.check("bits");
}
