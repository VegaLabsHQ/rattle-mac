//! Operators on the bits of integers, as in `language/src/Bits.antt` and `Operators.antt`.

fn bit_at(bits: u128, place: u32) -> bool {
    bits >> place & 1 == 1
}

/// `deposited`: a place is set if the mask has it and the bit is set whose place is the count of the mask's places
/// below.
pub fn deposited(width: u32, bits: u128, mask: u128) -> u128 {
    let (mut all, mut below) = (0, 0);
    for place in 0..width {
        if bit_at(mask, place) {
            all |= u128::from(bit_at(bits, below)) << place;
            below += 1;
        }
    }
    all
}

/// `extracted`: each set bit that the mask has goes to the place that is the count of the mask's places below.
pub fn extracted(width: u32, bits: u128, mask: u128) -> u128 {
    let (mut all, mut below) = (0, 0);
    for place in 0..width {
        if bit_at(mask, place) {
            all |= u128::from(bit_at(bits, place)) << below;
            below += 1;
        }
    }
    all
}

/// `carryless_product`, with this many places, and then those above: a place is set if an odd number of pairs of
/// places add up to it whose bits are both set.
pub fn carryless_product(width: u32, a: u128, b: u128) -> (u128, u128) {
    let (mut low, mut high) = (0, 0);
    for place in (0..width).filter(|place| bit_at(b, *place)) {
        // The bits of `a`, that many places further up.
        low ^= a << place;
        if place > 0 {
            high ^= a >> (width - place);
        }
    }
    (low & (u128::MAX >> (128 - width)), high)
}

/// `funnel_value`: the high half of both numbers side by side, moved to the left, or the low half of them, moved to
/// the right.
pub fn funnel(width: u32, is_left: bool, high: u128, low: u128, amount: u32) -> u128 {
    let bit = |place: u32| {
        if place < width {
            bit_at(low, place)
        } else {
            bit_at(high, place - width)
        }
    };
    let from = if is_left { width - amount } else { amount };
    (0..width)
        .filter(|place| bit(place + from))
        .fold(0, |all, place| all | 1 << place)
}

/// `ordering`: -1, 0 or 1, as the bits of an `i8`. It gets numbers with their signs.
pub fn ordering(is_signed: bool, width: u32, a: u128, b: u128) -> u128 {
    let is_less = |a: u128, b: u128| {
        if is_signed {
            let signed = |bits: u128| (bits << (128 - width)) as i128;
            signed(a) < signed(b)
        } else {
            a < b
        }
    };
    if is_less(a, b) {
        0xff
    } else {
        u128::from(is_less(b, a))
    }
}

#[test]
fn known_bits() {
    // The examples of PDEP and PEXT in Intel's manual use such masks.
    assert_eq!(deposited(32, 0b1011, 0b0110_1000_1000), 0b0100_1000_1000);
    assert_eq!(extracted(32, 0b0100_1000_1000, 0b0110_1000_1000), 0b1011);
    assert_eq!(deposited(8, 0xff, 0xa5), 0xa5);
    assert_eq!(extracted(8, 0xff, 0xa5), 0x0f);
    // (x^2 + x + 1)(x + 1) = x^3 + 1, and the example of PCLMULQDQ in Intel's white paper.
    assert_eq!(carryless_product(8, 0b111, 0b11), (0b1001, 0));
    let (a, b) = (0x7b5b_5465_7374_5665, 0x4869_2853_6861_7929);
    let (low, high) = carryless_product(64, a, b);
    assert_eq!(carryless_product(128, a, b).0, high << 64 | low);
    assert_eq!(funnel(8, true, 0x12, 0x34, 4), 0x23);
    assert_eq!(funnel(8, false, 0x12, 0x34, 4), 0x23);
    assert_eq!(funnel(8, true, 0x12, 0x34, 0), 0x12);
    assert_eq!(funnel(8, false, 0x12, 0x34, 0), 0x34);
    assert_eq!(ordering(true, 8, 0xff, 1), 0xff);
    assert_eq!(ordering(false, 8, 0xff, 1), 1);
    assert_eq!(ordering(false, 8, 7, 7), 0);
}
