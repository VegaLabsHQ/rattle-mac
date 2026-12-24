//! Every sum and difference of integers that the compiler checks for overflow in place, each in a function of its own. Those of
//! 128 bits are calls of the library. `run.ts` looks at what `translate` makes of the statements.

use std::hint::black_box;

macro_rules! checked {
    ($($ty:ident $sum:ident $difference:ident,)+) => {
        $(
            #[inline(never)]
            fn $sum(a: $ty, b: $ty) -> $ty {
                a + b
            }

            #[inline(never)]
            fn $difference(a: $ty, b: $ty) -> $ty {
                a - b
            }
        )+

        fn main() {
            $(
                let (a, b): ($ty, $ty) = (black_box(7), black_box(5));
                assert!($sum(a, b) == 12 && $difference(a, b) == 2);
            )+
        }
    };
}

checked! {
    i8 sum_i8 difference_i8,
    i16 sum_i16 difference_i16,
    i32 sum_i32 difference_i32,
    i64 sum_i64 difference_i64,
    isize sum_isize difference_isize,
    u8 sum_u8 difference_u8,
    u16 sum_u16 difference_u16,
    u32 sum_u32 difference_u32,
    u64 sum_u64 difference_u64,
    usize sum_usize difference_usize,
}
