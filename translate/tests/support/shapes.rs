//! The types that operations are tried on, and operands of them.

use super::batch::{Fill, Random};
use super::build::Builder;
use super::encode::{Code, term, ty};

/// A type of scalars, and how many bits it has.
#[derive(Clone, Copy)]
pub struct Scalar {
    pub name: &'static str,
    pub ty: fn() -> Code,
    pub width: u32,
    pub is_signed: bool,
}

macro_rules! scalars {
    ($($constant:ident: $name:ident $width:literal $is_signed:literal,)+) => {
        $(pub const $constant: Scalar = Scalar {
            name: stringify!($name), ty: ty::$name, width: $width, is_signed: $is_signed,
        };)+
    };
}

scalars! {
    U8: u8 8 false, U16: u16 16 false, U32: u32 32 false, U64: u64 64 false, U128: u128 128 false,
    I8: i8 8 true, I16: i16 16 true, I32: i32 32 true, I64: i64 64 true, I128: i128 128 true,
    F32: f32 32 false, F64: f64 64 false, BOOL: boolean 8 false, RAW: raw 64 false, ISIZE: isize 64 true,
}

pub const INTEGERS: [Scalar; 10] = [U8, U16, U32, U64, U128, I8, I16, I32, I64, I128];

/// Each type of lane that LLVM has a type of its own for, and `bool`, which has bits that no value sets.
pub const LANES: [Scalar; 9] = [U8, I16, U32, I64, U128, F32, F64, BOOL, RAW];

/// Every number of lanes up to that of the widest vector of bytes that a processor has. No vector that the
/// official tests use has more.
pub const COUNTS: [u32; 7] = [1, 2, 4, 8, 16, 32, 64];

impl Scalar {
    pub fn size(self) -> usize {
        self.width as usize / 8
    }

    /// The largest number that isn't negative.
    pub fn most(self) -> u128 {
        u128::MAX >> (128 - self.width + u32::from(self.is_signed))
    }
}

/// A scalar, or a vector of that many.
#[derive(Clone, Copy)]
pub struct Shape {
    pub lane: Scalar,
    pub count: Option<u32>,
}

impl Shape {
    /// How many numbers it has.
    pub fn lanes(self) -> usize {
        self.count.unwrap_or(1) as usize
    }

    pub fn size(self) -> usize {
        self.lanes() * self.lane.size()
    }

    /// The type, for a function that is being written.
    pub fn ty(self, it: &mut Builder) -> Code {
        match self.count {
            None => (self.lane.ty)(),
            Some(count) => it.ty(term::simd((self.lane.ty)(), count)),
        }
    }

    pub fn name(self) -> String {
        match self.count {
            None => self.lane.name.into(),
            Some(count) => format!("{}x{count}", self.lane.name),
        }
    }
}

/// A scalar, and each vector of this type.
pub fn shapes(lane: Scalar) -> impl Iterator<Item = Shape> {
    let counts = [None].into_iter().chain(COUNTS.map(Some));
    counts.map(move |count| Shape { lane, count })
}

/// Integers where something changes: the ends of both ranges, those next to them, and patterns of bits.
pub fn edges(width: u32) -> Vec<u128> {
    let mask = u128::MAX >> (128 - width);
    let top = 1 << (width - 1);
    let pattern = |byte: u8| u128::from_le_bytes([byte; 16]);
    let all = [
        0,
        1,
        2,
        3,
        top - 1,
        top,
        top + 1,
        mask - 1,
        mask,
        pattern(0x55),
        pattern(0xaa),
        pattern(0x0f),
        pattern(0xf0),
        1 << (width / 2),
        mask >> (width / 2),
    ];
    all.map(|bits| bits & mask).to_vec()
}

/// Operands that are two shapes of integers with this width: every pair of these numbers in every lane, and then
/// random ones. Also gives how many records the pairs take.
pub fn pairs(width: u32, lanes: usize) -> (usize, Fill) {
    // There are few enough bytes to take them all.
    let numbers = if width == 8 {
        (0..256).collect()
    } else {
        edges(width)
    };
    let (count, size) = (numbers.len(), width as usize / 8);
    let chosen = count * count;
    let fill = move |random: &mut Random, record: usize, own: &mut [u8]| {
        let (left, right) = own.split_at_mut(lanes * size);
        let both = left.chunks_mut(size).zip(right.chunks_mut(size));
        for (lane, (a, b)) in both.enumerate() {
            let (x, y) = if record < chosen {
                let pair = (record + lane * 7) % chosen;
                (numbers[pair / count], numbers[pair % count])
            } else {
                (random.bits(width), random.bits(width))
            };
            a.copy_from_slice(&x.to_le_bytes()[..size]);
            b.copy_from_slice(&y.to_le_bytes()[..size]);
        }
    };
    (chosen, Box::new(fill))
}
