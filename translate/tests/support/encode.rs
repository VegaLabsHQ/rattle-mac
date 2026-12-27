//! Writes packed MIR by hand.
//!
//! Each number here is a variant's position in `rattle/compiler/mir/src`. None is taken from the translator,
//! so that a mistake in how it reads a tag can't hide.

use std::ops::Deref;

/// Something that packed MIR has.
pub trait Put {
    /// Adds its bytes.
    fn put(&self, out: &mut Vec<u8>);
}

/// Bytes that are encoded already.
#[derive(Clone, Debug, Default)]
pub struct Code(pub Vec<u8>);

impl Put for Code {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

impl Put for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
}

impl Put for u8 {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self);
    }
}

impl Put for u32 {
    fn put(&self, out: &mut Vec<u8>) {
        match u8::try_from(*self) {
            Ok(short) if short < 255 => out.push(short),
            _ => {
                out.push(255);
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    }
}

impl Put for u64 {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

impl Put for u128 {
    fn put(&self, out: &mut Vec<u8>) {
        if let Ok(short) = u32::try_from(*self) {
            out.push(0);
            short.put(out);
        } else if let Ok(middle) = u64::try_from(*self) {
            out.push(1);
            middle.put(out);
        } else {
            out.push(2);
            out.extend_from_slice(&self.to_le_bytes());
        }
    }
}

impl Put for i64 {
    fn put(&self, out: &mut Vec<u8>) {
        let distance = if *self < 0 { -1 - *self } else { *self };
        (*self < 0).put(out);
        out.extend_from_slice(&distance.to_le_bytes());
    }
}

impl<T: Put> Put for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(value) = self {
            value.put(out);
        }
    }
}

impl<A: Put, B: Put> Put for (A, B) {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }
}

impl<T: Put> Put for [T] {
    fn put(&self, out: &mut Vec<u8>) {
        if self.is_empty() {
            return 0u32.put(out);
        }
        let mut own = Vec::new();
        self.iter().for_each(|element| element.put(&mut own));
        (self.len() as u32 + 1).put(out);
        out.extend_from_slice(&(own.len() as u32).to_le_bytes());
        out.extend(own);
    }
}

impl<T: Put> Put for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.deref().put(out);
    }
}

impl<T: Put, const N: usize> Put for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        self.as_slice().put(out);
    }
}

impl<T: Put + ?Sized> Put for &T {
    fn put(&self, out: &mut Vec<u8>) {
        (*self).put(out);
    }
}

/// These, one after the other.
pub fn all(parts: &[&dyn Put]) -> Code {
    let mut out = Vec::new();
    parts.iter().for_each(|part| part.put(&mut out));
    Code(out)
}

/// This many lists, each of which is all that is in the one before, but for the bytes that go ahead of it. It
/// is written at once, since to copy the inner ones for each would take too long.
pub fn nested(ahead: &[u8], levels: usize, innermost: &Code) -> Code {
    let mut out = Vec::new();
    for inside in (0..levels).rev() {
        let length = (ahead.len() + 5) * inside + innermost.0.len();
        out.extend_from_slice(ahead);
        2u32.put(&mut out); // One element.
        out.extend_from_slice(&(length as u32).to_le_bytes());
    }
    out.extend_from_slice(&innermost.0);
    Code(out)
}

/// A variant with this position and these fields.
pub fn node(tag: u8, parts: &[&dyn Put]) -> Code {
    let mut out = vec![tag];
    parts.iter().for_each(|part| part.put(&mut out));
    Code(out)
}

/// The id of the item with this path, which is a hash of its names.
pub fn id(path: &str) -> u64 {
    let step = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    let add = |hash, name: &str| step(name.bytes().fold(hash, step), 0xff);
    path.split("::").fold(0xcbf2_9ce4_8422_2325, add)
}

/// The id by which MIR calls a function of C.
pub fn import(name: &str) -> u64 {
    let step = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    let own = format!("{name}::adapter");
    step(own.bytes().fold(id("extern"), step), 0xff)
}

/// Types.
pub mod ty {
    use super::{Code, node};

    macro_rules! scalars {
        ($($name:ident = $($tag:literal)+;)+) => {
            $(pub fn $name() -> Code { Code(vec![$($tag),+]) })+
        };
    }

    scalars! {
        unit = 0; boolean = 1; usize = 2; isize = 3; raw = 4; non_null = 5;
        u8 = 6 0; u16 = 6 1; u32 = 6 2; u64 = 6 3; u128 = 6 4;
        i8 = 6 5; i16 = 6 6; i32 = 6 7; i64 = 6 8; i128 = 6 9;
        f32 = 7 0; f64 = 7 1; maybe_f32 = 8 0; maybe_f64 = 8 1;
    }

    /// The type that a parameter or a term is.
    pub fn term(index: u32) -> Code {
        node(9, &[&index])
    }
}

/// Generic terms.
pub mod term {
    use super::{Code, node};

    pub fn of(ty: Code) -> Code {
        node(0, &[&ty])
    }
    pub fn array(ty: Code, count: u64) -> Code {
        node(1, &[&ty, &count])
    }
    pub fn simd(ty: Code, count: u32) -> Code {
        node(2, &[&ty, &count])
    }
    pub fn uninit(ty: Code) -> Code {
        node(3, &[&ty])
    }
    pub fn named(id: u64, arguments: &[u32]) -> Code {
        node(4, &[&id, &arguments])
    }
    pub fn number(n: u64) -> Code {
        node(5, &[&n])
    }
    /// A vector whose type of lane and number of lanes are terms.
    pub fn simd_of(lane: u32, count: u32) -> Code {
        node(7, &[&lane, &count])
    }
    pub fn witness(id: u64, arguments: &[u32]) -> Code {
        node(8, &[&id, &arguments])
    }
    pub fn part(witness: u32, index: u32) -> Code {
        node(9, &[&witness, &index])
    }
}

/// Operands.
pub fn copy(local: u32) -> Code {
    node(0, &[&local])
}
pub fn constant(ty: Code, bits: u64) -> Code {
    node(1, &[&ty, &bits])
}
pub fn wide_constant(ty: Code, bits: u128) -> Code {
    node(2, &[&ty, &bits])
}
pub fn unit() -> Code {
    constant(ty::unit(), 0)
}

/// Places.
pub fn place(pointer: Code, ty: Code, projections: &[Code]) -> Code {
    all(&[&pointer, &ty, &projections])
}
pub fn field(variant: u32, index: u32) -> Code {
    node(0, &[&variant, &index])
}
pub fn element(index: Code) -> Code {
    node(1, &[&index])
}
pub fn further(index: Code) -> Code {
    node(2, &[&index])
}

/// Lets what comes before be at any address.
pub fn unaligned() -> Code {
    node(3, &[])
}

/// Generic arguments of a call.
pub fn known(index: u32) -> Code {
    node(0, &[&index])
}
pub fn from_table(table: Code) -> Code {
    node(1, &[&table])
}
pub fn table_part(table: Code, index: u32) -> Code {
    node(2, &[&table, &index])
}

/// What a call calls.
pub fn function(id: u64, arguments: &[Code]) -> Code {
    node(0, &[&id, &arguments])
}
pub fn method(source: Code, trait_id: u64, index: u32, more: &[Code]) -> Code {
    node(1, &[&source, &trait_id, &index, &more])
}
pub fn indirect(pointer: Code) -> Code {
    node(2, &[&pointer])
}
pub fn indirect_c(pointer: Code) -> Code {
    node(3, &[&pointer])
}

/// How an operator treats a result that doesn't fit.
pub const STRICT: u8 = 0;
pub const WRAPPING: u8 = 1;
pub const SATURATING: u8 = 2;
pub const ANY_NAN: u8 = 3;

/// The formats of floats.
pub const BINARY32: u8 = 0;
pub const BINARY64: u8 = 1;

/// Unary operators.
pub mod unary {
    use super::Code;

    pub fn neg() -> Code {
        Code(vec![0])
    }
    pub fn not() -> Code {
        Code(vec![1])
    }
    pub fn leading_zeros() -> Code {
        Code(vec![3])
    }
    pub fn swap_bytes() -> Code {
        Code(vec![6])
    }
    pub fn is_nan() -> Code {
        Code(vec![8])
    }
    pub fn canonical() -> Code {
        Code(vec![9])
    }
    pub fn sqrt(mode: u8) -> Code {
        Code(vec![10, mode])
    }
    /// Rounds up.
    pub fn ceil(mode: u8) -> Code {
        Code(vec![11, mode, 2])
    }
}

/// Binary operators.
pub mod binary {
    use super::Code;

    macro_rules! operators {
        ($($name:ident = $tag:literal,)+; $($plain:ident = $plain_tag:literal,)+) => {
            $(pub fn $name(mode: u8) -> Code { Code(vec![$tag, mode]) })+
            $(pub fn $plain() -> Code { Code(vec![$plain_tag]) })+
        };
    }

    operators! {
        add = 0, sub = 1, mul = 2, div = 3, rem = 4, min = 5, max = 6, minimum = 7, maximum = 8, shl = 14, shr = 15,;
        and = 10, or = 11, xor = 12, nand = 13, rotate_left = 16, bit_deposit = 18, bit_extract = 19,
        carryless_mul = 20, equal = 21, not_equal = 22, less = 23, greater = 25, three_way = 27,
    }
}

/// Expressions.
pub mod rvalue {
    use super::{Code, node};

    pub fn operand(source: Code) -> Code {
        node(0, &[&source])
    }
    pub fn unary(op: Code, ty: Code, a: Code) -> Code {
        node(1, &[&op, &ty, &a])
    }
    pub fn binary(op: Code, ty: Code, a: Code, b: Code) -> Code {
        node(2, &[&op, &ty, &a, &b])
    }
    pub fn mul_add(mode: u8, ty: Code, a: Code, b: Code, c: Code) -> Code {
        node(3, &[&mode, &ty, &a, &b, &c])
    }
    pub fn cast(from: Code, to: Code, source: Code) -> Code {
        node(4, &[&from, &to, &source])
    }
    pub fn truncating_cast(from: Code, to: Code, source: Code) -> Code {
        node(5, &[&from, &to, &source])
    }
    pub fn saturating_cast(from: Code, to: Code, source: Code) -> Code {
        node(6, &[&from, &to, &source])
    }
    pub fn bit_cast(from: Code, to: Code, source: Code) -> Code {
        node(7, &[&from, &to, &source])
    }
    pub fn rounding_cast(mode: u8, from: Code, to: Code, source: Code) -> Code {
        node(8, &[&mode, &from, &to, &source])
    }
    pub fn choose_bits(format: u8, source: Code) -> Code {
        node(9, &[&format, &source])
    }
    pub fn construct(ty: Code, variant: u32, fields: &[Code]) -> Code {
        node(10, &[&ty, &variant, &fields])
    }
    pub fn extract(source: Code, variant: u32, index: u32) -> Code {
        node(11, &[&source, &variant, &index])
    }
    pub fn variant_of(source: Code) -> Code {
        node(12, &[&source])
    }
    pub fn load(place: Code) -> Code {
        node(13, &[&place])
    }
    pub fn address_of(place: Code) -> Code {
        node(14, &[&place])
    }
    pub fn variant_at(place: Code) -> Code {
        node(15, &[&place])
    }
    pub fn size_of(ty: Code) -> Code {
        node(16, &[&ty])
    }
    pub fn align_of(ty: Code) -> Code {
        node(17, &[&ty])
    }
    pub fn size_from(source: Code) -> Code {
        node(18, &[&source])
    }
    pub fn const_value(index: u32) -> Code {
        node(20, &[&index])
    }
    pub fn is_same(a: Code, b: Code) -> Code {
        node(21, &[&a, &b])
    }
    pub fn function_pointer(function: Code) -> Code {
        node(22, &[&function])
    }
    pub fn c_function_pointer(id: u64) -> Code {
        node(23, &[&id])
    }
    pub fn table_pointer(index: u32) -> Code {
        node(24, &[&index])
    }
    pub fn static_pointer(id: u64) -> Code {
        node(25, &[&id])
    }
    pub fn thread_local_pointer(id: u64) -> Code {
        node(26, &[&id])
    }
    pub fn intrinsic(name: Code, operands: &[Code]) -> Code {
        node(27, &[&name, &operands])
    }
}

/// How an atomic operation is ordered.
pub const ACQUIRE_RELEASE: u8 = 0;
pub const SEQ_CST: u8 = 1;

/// Intrinsics.
pub mod intrinsic {
    use super::{Code, node};

    /// The high and the low half of a carryless product, in a struct of this type.
    pub fn widening_carryless_mul(pair: Code) -> Code {
        node(0, &[&4u8, &pair])
    }
    pub fn funnel_shl() -> Code {
        node(1, &[])
    }
    pub fn funnel_shr() -> Code {
        node(2, &[])
    }
    pub fn repeat(ty: Code) -> Code {
        node(4, &[&ty])
    }
    pub fn offset() -> Code {
        node(9, &[])
    }
    pub fn black_box(ty: Code) -> Code {
        node(5, &[&ty])
    }
    pub fn distance() -> Code {
        node(10, &[])
    }
    pub fn transmute(from: Code, to: Code) -> Code {
        node(6, &[&from, &to])
    }
    pub fn addr() -> Code {
        node(11, &[])
    }
    pub fn with_addr() -> Code {
        node(12, &[])
    }
    pub fn expose_provenance() -> Code {
        node(13, &[])
    }
    pub fn with_exposed_provenance() -> Code {
        node(14, &[])
    }
    pub fn atomic_load(order: u8, ty: Code) -> Code {
        node(17, &[&order, &ty])
    }
    pub fn atomic_store(order: u8, ty: Code) -> Code {
        node(18, &[&order, &ty])
    }
    pub fn swap(order: u8, ty: Code) -> Code {
        node(19, &[&order, &ty])
    }
    pub fn compare_exchange(order: u8, ty: Code) -> Code {
        node(20, &[&order, &ty])
    }
    pub fn fetch(op: Code, order: u8, ty: Code) -> Code {
        node(21, &[&op, &order, &ty])
    }
    pub fn fence() -> Code {
        node(22, &[])
    }
    pub fn system_call(name: &str) -> Code {
        let mut code = node(26, &[]);
        code.0.extend_from_slice(&(name.len() as u32).to_le_bytes());
        code.0.extend_from_slice(name.as_bytes());
        code
    }
}

/// Which lanes are active.
pub mod mask {
    use super::{Code, node};

    pub fn true_lanes(source: Code) -> Code {
        node(0, &[&source])
    }
    pub fn top_bits(source: Code) -> Code {
        node(1, &[&source])
    }
    pub fn set_bits(source: Code) -> Code {
        node(2, &[&source])
    }
    pub fn first_lanes(count: Code) -> Code {
        node(3, &[&count])
    }
}

/// Operations on vectors.
pub mod vector {
    use super::{Code, node};

    pub fn each_lane(rvalue: Code) -> Code {
        node(0, &[&rvalue])
    }
    pub fn fold(op: Code, start: Code, source: Code) -> Code {
        node(4, &[&op, &start, &source])
    }
    pub fn lane_indices() -> Code {
        node(2, &[])
    }
    pub fn get_lane(source: Code, index: Code) -> Code {
        node(5, &[&source, &index])
    }
    pub fn shuffle(first: Code, second: Code, indices: &[u32]) -> Code {
        node(7, &[&first, &second, &indices])
    }
    pub fn shuffle_by(first: Code, second: Code, indices: Code) -> Code {
        node(8, &[&first, &second, &indices])
    }
    pub fn swizzle(table: Code, indices: Code) -> Code {
        swizzle_in(None, table, indices)
    }
    /// Each index is for the block of the table that its own lane is in.
    pub fn swizzle_in(block: Option<u32>, table: Code, indices: Code) -> Code {
        node(9, &[&block, &table, &indices])
    }
    pub fn to_bools(mask: Code) -> Code {
        node(10, &[&mask])
    }
    pub fn to_bitmask(source: Code) -> Code {
        node(11, &[&source])
    }
    pub fn from_array(source: Code) -> Code {
        node(12, &[&source])
    }
    pub fn to_array(source: Code) -> Code {
        node(13, &[&source])
    }
    pub fn reinterpret(source: Code) -> Code {
        node(14, &[&source])
    }
    pub fn masked_load(mask: Code, pointer: Code, fallback: Code) -> Code {
        node(15, &[&mask, &pointer, &fallback])
    }
    pub fn gather(mask: Code, pointers: Code, fallback: Code) -> Code {
        node(16, &[&mask, &pointers, &fallback])
    }
    pub fn masked_store(mask: Code, pointer: Code, source: Code) -> Code {
        node(17, &[&mask, &pointer, &source])
    }
    pub fn scatter(mask: Code, pointers: Code, source: Code) -> Code {
        node(18, &[&mask, &pointers, &source])
    }
    pub fn sha256_rounds(state: Code, words: Code) -> Code {
        node(19, &[&state, &words])
    }
    pub fn sha256_schedule(words: Code) -> Code {
        node(20, &[&words])
    }
}

/// Constants of an impl.
pub mod impl_constant {
    use super::{Code, node};

    /// One whose value a static has.
    pub fn in_static(id: u64) -> Code {
        node(0, &[&id])
    }
    /// Another trait's constant, of a witness that the impl has as this parameter.
    pub fn forwarded(parameter: u32, trait_id: u64, index: u32) -> Code {
        node(1, &[&parameter, &trait_id, &index])
    }
    /// The number that the impl has as this parameter.
    pub fn parameter(parameter: u32) -> Code {
        node(2, &[&parameter])
    }
}

/// Operations on many bytes.
pub const COPY_BYTES: u8 = 0;
pub const COPY_NONOVERLAPPING: u8 = 1;
pub const FILL_BYTES: u8 = 2;
pub const COMPARE_BYTES: u8 = 3;

/// Statements.
pub mod statement {
    use super::{Code, node};

    pub fn assign(local: u32, rvalue: Code) -> Code {
        node(0, &[&local, &rvalue])
    }
    pub fn store(place: Code, source: Code) -> Code {
        node(1, &[&place, &source])
    }
    pub fn vector(local: u32, op: Code) -> Code {
        node(2, &[&local, &op])
    }
    pub fn bulk(local: u32, op: u8, operands: &[Code]) -> Code {
        node(3, &[&local, &op, &operands])
    }
    pub fn call(local: u32, function: Code, operands: &[Code]) -> Code {
        node(4, &[&local, &function, &operands])
    }
    pub fn read_constant(local: u32, source: Code, trait_id: u64, index: u32) -> Code {
        node(5, &[&local, &source, &trait_id, &index])
    }
    pub fn with_storage(local: u32, ty: Code, body: &[Code]) -> Code {
        node(6, &[&local, &ty, &body])
    }
    pub fn with_witness(
        table: Code,
        trait_id: u64,
        terms: &[Code],
        variables: &[Code],
        body: &[Code],
    ) -> Code {
        node(7, &[&table, &trait_id, &terms, &variables, &body])
    }
    pub fn cond(test: Code, on_true: &[Code], on_false: &[Code]) -> Code {
        node(8, &[&test, &on_true, &on_false])
    }
    /// Each arm has its keys and its body.
    pub fn switch(test: Code, arms: &[(Vec<u128>, Vec<Code>)], otherwise: &[Code]) -> Code {
        node(9, &[&test, &arms, &otherwise])
    }
    pub fn block(body: &[Code]) -> Code {
        node(10, &[&body])
    }
    pub fn repeat(body: &[Code]) -> Code {
        node(11, &[&body])
    }
    pub fn exit(depth: u32) -> Code {
        node(12, &[&depth])
    }
    pub fn give(source: Code) -> Code {
        node(13, &[&source])
    }
    pub fn label(number: u32) -> Code {
        node(14, &[&number])
    }
    pub fn abort(kind: u8) -> Code {
        node(15, &[&kind])
    }
    pub fn unreachable() -> Code {
        node(16, &[])
    }
}

/// Initial values.
pub mod initial {
    use super::{Code, Put, node};

    pub fn scalar(ty: Code, bits: u128) -> Code {
        node(0, &[&ty, &bits])
    }
    pub fn aggregate(ty: Code, variant: u32, fields: &[Code]) -> Code {
        node(1, &[&ty, &variant, &fields])
    }
    /// An array of bytes, which has none in place of its count.
    pub fn string(ty: Code, bytes: &[u8]) -> Code {
        let mut code = node(1, &[&ty, &0u32]);
        1u32.put(&mut code.0);
        code.0
            .extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        code.0.extend_from_slice(bytes);
        code
    }
    pub fn pointer(id: u64, offset: u64) -> Code {
        node(4, &[&id, &offset])
    }
    pub fn function(id: u64, arguments: &[u32]) -> Code {
        node(2, &[&id, &arguments])
    }
    pub fn repeat(ty: Code, count: u64, element: Code) -> Code {
        node(5, &[&ty, &count, &[element]])
    }
}
