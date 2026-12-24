//! Operations on vectors, against the definitions of the official semantics. Each is tried on every type of lane
//! and number of lanes that it takes.

mod reference;
mod support;

use reference::vectors::{loaded, shuffled, stored, swizzled};
use reference::{lane, lanes, set_lane, sha256};
use support::batch::{Batch, Random, Record, copy_bytes, moved, window};
use support::encode::{Code, mask, statement, ty, vector};
use support::shapes::{BOOL, COUNTS, INTEGERS, ISIZE, LANES, RAW, Scalar, Shape, U8, U32, edges};

/// A vector of this many of a type.
fn vector_of(lane: Scalar, count: u32) -> Shape {
    let count = Some(count);
    Shape { lane, count }
}

/// Reads an operand of this shape.
fn operand(record: &mut Record, shape: Shape) -> Code {
    let own = shape.ty(&mut record.it);
    record.operand(own, shape.size())
}

/// Computes a vector, and writes it as a result.
fn compute(record: &mut Record, result: Shape, operation: Code) {
    let own = result.ty(&mut record.it);
    let value = record.it.set_vector(own.clone(), operation);
    record.result(own, result.size(), value);
}

/// A number that isn't negative, where often only the upper half of its bits makes it large. Who looks at the lower
/// half alone takes it for this small one.
fn seemingly(random: &mut Random, of: Scalar, small: u128) -> u128 {
    let most = of.most();
    if random.below(4) > 0 {
        return small.min(most);
    }
    let places = u64::from(of.width / 2 - u32::from(of.is_signed));
    let place = of.width / 2 + random.below(places) as u32;
    (small | 1 << place).min(most)
}

/// The bits of some value of a type.
fn any_value(random: &mut Random, of: Scalar) -> u128 {
    if of.name == BOOL.name {
        u128::from(random.below(2))
    } else {
        random.bits(of.width)
    }
}

/// Fills an operand with any values.
fn fill_any(random: &mut Random, of: Scalar, own: &mut [u8]) {
    for number in 0..own.len() / of.size() {
        set_lane(own, of.width, number, any_value(random, of));
    }
}

// ---- Masks

/// Each way to say which lanes are active.
#[derive(Clone, Copy)]
enum Kind {
    TrueLanes,
    TopBits,
    SetBits,
    FirstLanes,
}

/// An operand that says which lanes of a vector are active.
#[derive(Clone, Copy)]
struct Mask {
    kind: Kind,
    own: Shape,
    /// How many lanes that vector has.
    count: u32,
}

impl Mask {
    /// One of the kinds, which this number chooses, with an operand of a type that it chooses too.
    fn chosen(number: usize, count: u32) -> Self {
        let of = INTEGERS[number % INTEGERS.len()];
        let kinds = [
            Kind::TrueLanes,
            Kind::TopBits,
            Kind::SetBits,
            Kind::FirstLanes,
        ];
        let kind = kinds[number % kinds.len()];
        let own = match kind {
            Kind::TrueLanes => vector_of(BOOL, count),
            Kind::TopBits => vector_of(of, count),
            Kind::SetBits => {
                // It has no sign, and at least a bit for each lane.
                let has_room = |it: &Scalar| !it.is_signed && it.width >= count;
                let all: Vec<Scalar> = INTEGERS.into_iter().filter(has_room).collect();
                let lane = all[number % all.len()];
                Shape { lane, count: None }
            }
            Kind::FirstLanes => Shape {
                lane: of,
                count: None,
            },
        };
        Mask { kind, own, count }
    }

    fn name(self) -> String {
        let kind = match self.kind {
            Kind::TrueLanes => "true_lanes",
            Kind::TopBits => "top_bits",
            Kind::SetBits => "set_bits",
            Kind::FirstLanes => "first_lanes",
        };
        format!("{kind} of {}", self.own.name())
    }

    fn code(self, record: &mut Record) -> Code {
        let source = operand(record, self.own);
        match self.kind {
            Kind::TrueLanes => mask::true_lanes(source),
            Kind::TopBits => mask::top_bits(source),
            Kind::SetBits => mask::set_bits(source),
            Kind::FirstLanes => mask::first_lanes(source),
        }
    }

    /// The first records have each number of first lanes, or lanes that are all or none active.
    fn fill(self, random: &mut Random, record: usize, own: &mut [u8]) {
        let of = self.own.lane;
        if let Kind::FirstLanes = self.kind {
            let count = u128::from(self.count);
            let most = of.most();
            let value = match record as u128 {
                number if number <= count + 1 => number.min(most),
                number if number == count + 2 => most,
                _ if random.below(4) == 0 => random.bits(of.width) & most,
                _ => {
                    let small = u128::from(random.word()) % (count + 2).min(most);
                    seemingly(random, of, small)
                }
            };
            return set_lane(own, of.width, 0, value);
        }
        match record {
            0 => own.fill(0),
            1 if of.name == BOOL.name => own.fill(1),
            1 => own.fill(0xff),
            _ => fill_any(random, of, own),
        }
    }

    /// How many records it chooses the operand of.
    fn chosen_records(self) -> usize {
        self.count as usize + 3
    }

    /// `is_active`, for each lane.
    fn active(self, own: &[u8]) -> Vec<bool> {
        let of = self.own.lane;
        let first = lane(own, of.width, 0);
        let is_active = |number: usize| match self.kind {
            Kind::TrueLanes => own[number] == 1,
            Kind::TopBits => lane(own, of.width, number) >> (of.width - 1) == 1,
            Kind::SetBits => first >> number & 1 == 1,
            Kind::FirstLanes => (number as u128) < first,
        };
        (0..self.count as usize).map(is_active).collect()
    }
}

fn masks(batch: &mut Batch) {
    let mut add = |mask: Mask| {
        let mut record = Record::new();
        let code = mask.code(&mut record);
        let result = vector_of(BOOL, mask.count);
        compute(&mut record, result, vector::to_bools(code));
        let name = format!("{} for {} lanes", mask.name(), mask.count);
        let fill = move |random: &mut Random, record: usize, own: &mut [u8]| {
            mask.fill(random, record, own);
        };
        let expect = move |own: &[u8], results: &mut [u8]| {
            for (result, is_active) in results.iter_mut().zip(mask.active(own)) {
                *result = u8::from(is_active);
            }
        };
        batch.add(
            name,
            record,
            mask.chosen_records(),
            Box::new(fill),
            Box::new(expect),
        );
    };
    for count in COUNTS {
        for lane in INTEGERS {
            let kind = Kind::FirstLanes;
            let own = Shape { lane, count: None };
            add(Mask { kind, own, count });
        }
        for number in 0..3 {
            add(Mask::chosen(number, count));
        }
    }
    // More lanes than a `u8` has numbers.
    for lane in [U8, INTEGERS[4], INTEGERS[5]] {
        let (kind, own) = (Kind::FirstLanes, Shape { lane, count: None });
        let count = 512;
        add(Mask { kind, own, count });
    }
}

// ---- Moving lanes

/// The second vector has as many lanes as the first, or another count.
fn shuffles(batch: &mut Batch) {
    for (number, of) in LANES.into_iter().enumerate() {
        for (at, count) in COUNTS.into_iter().enumerate() {
            for second in [count, if count == 2 { 1 } else { 2 }] {
                let by = INTEGERS[(number + at + second as usize) % INTEGERS.len()];
                let [a, b] = [count, second].map(|count| vector_of(of, count));
                let indices = vector_of(by, count);
                let mut record = Record::new();
                let all = [a, b, indices].map(|shape| operand(&mut record, shape));
                let [first, last, chosen] = all;
                compute(&mut record, a, vector::shuffle_by(first, last, chosen));
                let numbers = a.size() + b.size();
                let both = u64::from(count + second);
                let fill = move |random: &mut Random, record: usize, own: &mut [u8]| {
                    let (lanes, indices) = own.split_at_mut(numbers);
                    fill_any(random, of, lanes);
                    for number in 0..count as usize {
                        // First each index in each lane.
                        let index = if record < both as usize {
                            (record + number) as u64 % both
                        } else {
                            random.below(both)
                        };
                        set_lane(indices, by.width, number, u128::from(index));
                    }
                };
                let expect = move |own: &[u8], results: &mut [u8]| {
                    let (first, rest) = own.split_at(a.size());
                    let (second, indices) = rest.split_at(b.size());
                    let [first, second] = [first, second].map(|own| lanes(own, of.width));
                    let all = shuffled(&first, &second, &lanes(indices, by.width));
                    put(results, of, &all);
                };
                let (name, by) = (a.name(), by.name);
                let name = format!("shuffle_by of {name} and {second} by {by}");
                batch.add(
                    name,
                    record,
                    both as usize,
                    Box::new(fill),
                    Box::new(expect),
                );
            }
        }
    }
}

/// Writes these lanes.
fn put(results: &mut [u8], of: Scalar, all: &[u128]) {
    for (number, value) in all.iter().enumerate() {
        set_lane(results, of.width, number, *value);
    }
}

/// Shuffles by fixed numbers of lanes, where the two vectors and the result have different counts.
fn fixed_shuffles(batch: &mut Batch) {
    for (number, of) in LANES.into_iter().enumerate() {
        for [first, second, count] in [[4, 4, 4], [2, 16, 2], [16, 2, 2], [8, 1, 16], [1, 64, 64]] {
            let mut random = Random::new(number as u64);
            let both = u64::from(first + second);
            let indices: Vec<u32> = (0..count).map(|_| random.below(both) as u32).collect();
            let [a, b] = [first, second].map(|count| vector_of(of, count));
            let mut record = Record::new();
            let [x, y] = [a, b].map(|shape| operand(&mut record, shape));
            let result = vector_of(of, count);
            compute(&mut record, result, vector::shuffle(x, y, &indices));
            let fill =
                move |random: &mut Random, _: usize, own: &mut [u8]| fill_any(random, of, own);
            let expect = move |own: &[u8], results: &mut [u8]| {
                let (first, second) = own.split_at(a.size());
                let [first, second] = [first, second].map(|own| lanes(own, of.width));
                let indices: Vec<u128> = indices.iter().map(|index| u128::from(*index)).collect();
                put(results, of, &shuffled(&first, &second, &indices));
            };
            let name = format!("shuffle of {} and {second} to {count}", a.name());
            batch.add(name, record, 0, Box::new(fill), Box::new(expect));
        }
    }
}

/// Tables of integers, whole and in blocks of every size. The indices have the type of the table or another.
fn swizzles(batch: &mut Batch) {
    for (number, of) in INTEGERS.into_iter().enumerate() {
        for (at, count) in COUNTS.into_iter().enumerate() {
            let table = vector_of(of, count);
            let sizes = COUNTS.into_iter().filter(|size| *size <= count);
            let blocks = [None].into_iter().chain(sizes.map(Some));
            for (which, block) in blocks.enumerate() {
                let by = if which % 2 == 0 {
                    of
                } else {
                    INTEGERS[(number + at + which) % INTEGERS.len()]
                };
                let own = vector_of(by, count);
                let mut record = Record::new();
                let [entries, indices] = [table, own].map(|shape| operand(&mut record, shape));
                compute(
                    &mut record,
                    table,
                    vector::swizzle_in(block, entries, indices),
                );
                let size = block.unwrap_or(count);
                // Every index in the block, the two after it and the largest.
                let chosen = size as usize + 3;
                let fill = move |random: &mut Random, record: usize, all: &mut [u8]| {
                    let (entries, indices) = all.split_at_mut(table.size());
                    fill_any(random, of, entries);
                    for number in 0..count as usize {
                        let most = by.most();
                        let index = if record < chosen {
                            match (record + number) % chosen {
                                index if index == chosen - 1 => most,
                                index => (index as u128).min(most),
                            }
                        } else if random.below(4) == 0 {
                            random.bits(by.width) & most
                        } else {
                            let small = u128::from(random.below(2 * u64::from(size)));
                            seemingly(random, by, small)
                        };
                        set_lane(indices, by.width, number, index);
                    }
                };
                let expect = move |all: &[u8], results: &mut [u8]| {
                    let (entries, indices) = all.split_at(table.size());
                    let [entries, indices] =
                        [(entries, of), (indices, by)].map(|(own, of)| lanes(own, of.width));
                    let block = block.map(|size| size as usize);
                    put(results, of, &swizzled(block, &entries, &indices));
                };
                let name = format!("swizzle of {} in {block:?} by {}", table.name(), by.name);
                batch.add(name, record, chosen, Box::new(fill), Box::new(expect));
            }
        }
    }
    // A table that has another count than the indices.
    for (entries, count) in [(2, 16), (16, 2), (64, 16), (16, 64)] {
        let [table, own] = [entries, count].map(|count| vector_of(U8, count));
        let mut record = Record::new();
        let [x, indices] = [table, own].map(|shape| operand(&mut record, shape));
        compute(&mut record, own, vector::swizzle(x, indices));
        let fill = move |random: &mut Random, _: usize, all: &mut [u8]| {
            let (first, indices) = all.split_at_mut(table.size());
            fill_any(random, U8, first);
            for index in indices {
                *index = random.below(u64::from(2 * entries)) as u8;
            }
        };
        let expect = move |all: &[u8], results: &mut [u8]| {
            let (first, indices) = all.split_at(table.size());
            let [first, indices] = [first, indices].map(|own| lanes(own, 8));
            put(results, U8, &swizzled(None, &first, &indices));
        };
        let name = format!("swizzle of {} by {count}", table.name());
        batch.add(name, record, 0, Box::new(fill), Box::new(expect));
    }
}

/// The same bytes as those of another vector, whose lanes may have another size.
fn reinterpretations(batch: &mut Batch) {
    for from in LANES {
        for to in LANES {
            // No byte but 0 and 1 is a `bool`.
            let fill_with = if to.name == BOOL.name { BOOL } else { from };
            for bytes in [16, 32, 64] {
                let shape = |lane: Scalar| vector_of(lane, bytes * 8 / lane.width);
                let mut record = Record::new();
                let source = operand(&mut record, shape(from));
                compute(&mut record, shape(to), vector::reinterpret(source));
                let fill = move |random: &mut Random, _: usize, own: &mut [u8]| {
                    fill_any(random, fill_with, own);
                };
                let expect = |own: &[u8], results: &mut [u8]| results.copy_from_slice(own);
                let name = format!("reinterpret of {} as {}", shape(from).name(), to.name);
                batch.add(name, record, 0, Box::new(fill), Box::new(expect));
            }
        }
    }
}

// ---- Memory

/// An operation that touches memory only at its active lanes.
#[derive(Clone, Copy)]
struct Access {
    is_load: bool,
    /// Whether each lane has a pointer of its own.
    is_scattered: bool,
    own: Shape,
    mask: Mask,
    /// Whether one scalar stands for every lane of the fallback.
    has_one_fallback: bool,
}

impl Access {
    /// The memory that active lanes may touch is a window at the edge of a page, beside which nothing may be
    /// touched. It has room for two vectors.
    fn window(self) -> usize {
        2 * self.own.size()
    }

    /// The type of what says where the lanes are, by their distance from the window.
    fn distances(self) -> Shape {
        Shape {
            lane: ISIZE,
            count: self.own.count.filter(|_| self.is_scattered),
        }
    }

    /// The value that is stored, or the fallback.
    fn value(self) -> Shape {
        Shape {
            count: self.own.count.filter(|_| !self.has_one_fallback),
            ..self.own
        }
    }

    /// The parts of the operands: the mask, the side of the page, the distances, the value and the memory.
    fn parts(self) -> [usize; 5] {
        let [mask, distances, value] = [self.mask.own, self.distances(), self.value()];
        [
            mask.size(),
            8,
            distances.size(),
            value.size(),
            self.window(),
        ]
    }

    fn add(self, batch: &mut Batch) {
        let (mut record, size) = (Record::new(), self.window());
        let mask = self.mask.code(&mut record);
        let side = record.operand(ty::u64(), 8);
        let distances = operand(&mut record, self.distances());
        let value = operand(&mut record, self.value());
        let memory = record.operand_at(size);
        let at = window(&mut record.it, side, size);
        copy_bytes(&mut record.it, at.clone(), memory, size);
        let pointers = if self.is_scattered {
            let own = vector_of(RAW, self.mask.count).ty(&mut record.it);
            let each = vector::each_lane(moved(at.clone(), distances));
            record.it.set_vector(own, each)
        } else {
            record.it.set(ty::raw(), moved(at.clone(), distances))
        };
        if self.is_load {
            let load = if self.is_scattered {
                vector::gather
            } else {
                vector::masked_load
            };
            compute(&mut record, self.own, load(mask, pointers, value));
        } else {
            let store = if self.is_scattered {
                vector::scatter
            } else {
                vector::masked_store
            };
            let nothing = record.it.variable(ty::unit());
            let store = statement::vector(nothing, store(mask, pointers, value));
            record.it.add(store);
        }
        // Whatever the operation is, this shows all that is in the window after it.
        let to = record.result_at(size);
        copy_bytes(&mut record.it, to, at, size);

        let name = match (self.is_load, self.is_scattered) {
            (true, false) => "masked_load",
            (true, true) => "gather",
            (false, false) => "masked_store",
            (false, true) => "scatter",
        };
        let name = format!("{name} of {} in {}", self.own.name(), self.mask.name());
        let chosen = self.mask.chosen_records();
        let fill = move |random: &mut Random, record: usize, own: &mut [u8]| {
            self.fill(random, record, own);
        };
        let expect = move |own: &[u8], results: &mut [u8]| self.expect(own, results);
        batch.add(name, record, chosen, Box::new(fill), Box::new(expect));
    }

    fn fill(self, random: &mut Random, record: usize, own: &mut [u8]) {
        let mut rest = own;
        let [mask, side, distances, value, memory] = self.parts().map(|size| {
            let (part, after) = std::mem::take(&mut rest).split_at_mut(size);
            rest = after;
            part
        });
        self.mask.fill(random, record, mask);
        side.copy_from_slice(&random.below(2).to_le_bytes());
        fill_any(random, self.own.lane, value);
        fill_any(random, self.own.lane, memory);

        let active = self.mask.active(mask);
        let (size, window) = (self.own.lane.size() as i64, self.window() as i64);
        // A lane that isn't active may be anywhere.
        let mut far = || random.word() as i64;
        let all: Vec<i64> = if self.is_scattered {
            let places = window / size;
            let place = |is_active: &bool| {
                let far = far();
                if *is_active {
                    far.rem_euclid(places) * size
                } else {
                    far
                }
            };
            active.iter().map(place).collect()
        } else {
            let first = active.iter().position(|it| *it);
            let last = active.iter().rposition(|it| *it);
            let distance = match (first, last) {
                (Some(first), Some(last)) => {
                    // The first active lane may be the first in the window, and the last one the last.
                    let least = -(first as i64) * size;
                    let most = window - (last as i64 + 1) * size;
                    match far().rem_euclid(4) {
                        0 => least,
                        1 => most,
                        _ => least + far().rem_euclid((most - least) / size + 1) * size,
                    }
                }
                _ => far(),
            };
            vec![distance]
        };
        for (part, distance) in distances.chunks_mut(8).zip(all) {
            part.copy_from_slice(&distance.to_le_bytes());
        }
    }

    fn expect(self, own: &[u8], results: &mut [u8]) {
        let mut rest = own;
        let [mask, _, distances, value, memory] = self.parts().map(|size| {
            let (part, after) = rest.split_at(size);
            rest = after;
            part
        });
        let (active, size) = (self.mask.active(mask), self.own.lane.size());
        let distance = |number: usize| lane(distances, 64, number) as i64;
        let place = |number: usize| {
            if self.is_scattered {
                distance(number)
            } else {
                distance(0).wrapping_add((number * size) as i64)
            }
        };
        let places: Vec<i64> = (0..active.len()).map(place).collect();
        if self.is_load {
            let fallback = value.repeat(self.own.size() / value.len());
            let all = loaded(memory, size, &active, &places, &fallback);
            let (vector, after) = results.split_at_mut(all.len());
            vector.copy_from_slice(&all);
            after.copy_from_slice(memory);
        } else {
            let all = stored(memory, size, &active, &places, value);
            results.copy_from_slice(&all);
        }
    }
}

fn accesses(batch: &mut Batch) {
    for (number, of) in LANES.into_iter().enumerate() {
        for (at, count) in COUNTS.into_iter().enumerate() {
            for (which, (is_load, is_scattered)) in
                [(true, false), (true, true), (false, false), (false, true)]
                    .into_iter()
                    .enumerate()
            {
                let access = Access {
                    is_load,
                    is_scattered,
                    own: vector_of(of, count),
                    mask: Mask::chosen(number + at + which, count),
                    has_one_fallback: is_load && (number + at) % 3 == 0,
                };
                access.add(batch);
            }
        }
    }
}

// ---- SHA-256

fn sha256_steps(batch: &mut Batch) {
    let words =
        |own: &[u8]| -> Vec<u32> { lanes(own, 32).into_iter().map(|word| word as u32).collect() };
    let fill = |random: &mut Random, record: usize, own: &mut [u8]| {
        // Every edge in every lane, and then any.
        let edges = edges(32);
        for number in 0..own.len() / 4 {
            let word = match edges.get(record) {
                Some(_) => edges[(record + number) % edges.len()],
                None => random.bits(32),
            };
            set_lane(own, 32, number, word);
        }
    };
    let put_words = |results: &mut [u8], all: &[u32]| {
        for (own, word) in results.chunks_mut(4).zip(all) {
            own.copy_from_slice(&word.to_le_bytes());
        }
    };
    let [four, eight, sixteen] = [4, 8, 16].map(|count| vector_of(U32, count));

    let mut record = Record::new();
    let [state, sums] = [eight, four].map(|shape| operand(&mut record, shape));
    compute(&mut record, eight, vector::sha256_rounds(state, sums));
    let expect = move |own: &[u8], results: &mut [u8]| {
        let (state, sums) = own.split_at(32);
        let (state, sums) = (words(state), words(sums));
        let all = sha256::rounds(state.try_into().unwrap(), sums.try_into().unwrap());
        put_words(results, &all);
    };
    let chosen = edges(32).len();
    batch.add(
        "sha256_rounds".into(),
        record,
        chosen,
        Box::new(fill),
        Box::new(expect),
    );

    let mut record = Record::new();
    let earlier = operand(&mut record, sixteen);
    compute(&mut record, four, vector::sha256_schedule(earlier));
    let expect = move |own: &[u8], results: &mut [u8]| {
        put_words(results, &sha256::schedule(words(own).try_into().unwrap()));
    };
    batch.add(
        "sha256_schedule".into(),
        record,
        chosen,
        Box::new(fill),
        Box::new(expect),
    );
}

#[test]
fn every_operation_gives_what_its_definition_says() {
    let mut batch = Batch::new();
    masks(&mut batch);
    shuffles(&mut batch);
    fixed_shuffles(&mut batch);
    swizzles(&mut batch);
    reinterpretations(&mut batch);
    accesses(&mut batch);
    sha256_steps(&mut batch);
    batch.check("vectors");
}
