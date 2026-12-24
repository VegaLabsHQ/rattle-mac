// Computes what the rows of the table give, as `logic/semantics/language/src/Operators.antt` has it and without the compiler
// that is judged.
//
// usage: twin PLAN RECORDS [CHUNK [GROUP]]
//
// `rows make` writes the plan. RECORDS gets the records that the program of the same rows prints. With a chunk or a group, that
// is the program of `rows trace`. The output has the count of all cases, of those that have a result, and of those that give a
// NaN.
//
// Integers are computed exactly and then brought into their range. What is about the bits of a float, such as conversions and
// rounding to a whole number, uses only integers. The rest are the operators of C and functions of the system.

#include <assert.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef unsigned __int128 u128;
typedef uint64_t u64;
// The exact result of any one operator on integers of 128 bits.
typedef signed _BitInt(320) integer;
typedef unsigned _BitInt(256) product;

// ---- The rows. `twin.ts` writes a line of `rows.inc` for each, with the names that `rows list` gives. One that isn't here
// ---- makes this fail to compile.

enum type {
    type_u8, type_u16, type_u32, type_u64, type_u128, type_usize, type_i8, type_i16, type_i32, type_i64, type_i128, type_isize,
    type_bool, type_raw, type_nonnull, type_f32, type_f64, type_maybe_f32, type_maybe_f64,
};

enum mode { mode_none, mode_Strict, mode_Wrapping, mode_Saturating, mode_AnyNan };

enum way { way_none, way_TowardZero, way_TowardNegative, way_TowardPositive, way_TiesAway, way_TiesEven };

enum after { after_none, after_Canonical, after_IsNan };

enum op {
    op_Neg, op_Not, op_Abs, op_LeadingZeros, op_TrailingZeros, op_CountOnes, op_SwapBytes, op_ReverseBits, op_IsNan, op_Canonical,
    op_Sqrt, op_ToWhole,
    op_Add, op_Sub, op_Mul, op_Div, op_Rem, op_Min, op_Max, op_Minimum, op_Maximum, op_CopySign, op_BitAnd, op_BitOr, op_BitXor,
    op_BitNand, op_Shl, op_Shr, op_RotateLeft, op_RotateRight, op_BitDeposit, op_BitExtract, op_CarrylessMul, op_Eq, op_Ne, op_Lt,
    op_Le, op_Gt, op_Ge, op_ThreeWay,
    op_MulAdd, op_Cast, op_TruncatingCast, op_SaturatingCast, op_BitCast, op_RoundingCast, op_ChooseBits,
    op_OverflowingAdd, op_OverflowingSub, op_OverflowingMul, op_WideningMul, op_WideningCarrylessMul,
    op_FunnelShl, op_FunnelShr, op_Select,
    op_MulThenAdd, op_MulThenSub, op_SubOfMul, op_ErrorOfMul, op_DivisionHolds,
};

struct row {
    enum op op;
    enum mode mode;
    enum way way;
    enum after after;
    int operand_count;
    enum type operands[4];
    int result_count;
    enum type results[2];
};

static const struct row rows[] = {
#include "rows.inc"
};

static bool is_float(enum type t) { return t >= type_f32; }
static bool is_maybe(enum type t) { return t >= type_maybe_f32; }
static bool is_binary32(enum type t) { return t == type_f32 || t == type_maybe_f32; }
static bool is_signed(enum type t) { return t >= type_i8 && t <= type_isize; }

static int width(enum type t) {
    switch (t) {
    case type_u8: case type_i8: return 8;
    case type_u16: case type_i16: return 16;
    case type_u32: case type_i32: case type_f32: case type_maybe_f32: return 32;
    case type_u128: case type_i128: return 128;
    case type_bool: return 1;
    default: return 64;
    }
}

// ---- Integers

static u128 ones(int count) { return count == 128 ? ~(u128)0 : ((u128)1 << count) - 1; }

static integer read_integer(enum type t, u128 bits) {
    integer n = bits;
    if (is_signed(t) && bits >> (width(t) - 1)) n -= (integer)1 << width(t);
    return n;
}

static integer least(enum type t) { return is_signed(t) ? -((integer)1 << (width(t) - 1)) : 0; }
static integer most(enum type t) { return ((integer)1 << (width(t) - is_signed(t))) - 1; }
static bool fits(enum type t, integer n) { return least(t) <= n && n <= most(t); }
static u128 to_bits(enum type t, integer n) { return (u128)n & ones(width(t)); }

// Gives false if there is no result. This is so for all that follow.
static bool integer_result(enum mode mode, enum type t, integer n, u128 *result) {
    if (mode == mode_Strict && !fits(t, n)) return false;
    if (mode == mode_Saturating) n = n < least(t) ? least(t) : n > most(t) ? most(t) : n;
    *result = to_bits(t, n);
    return true;
}

static int top_bit(u128 n) {
    int top = -1;
    for (; n; n >>= 1) top++;
    return top;
}

// Divides as one does by hand.
static u128 divide(u128 n, u128 by, u128 *rest) {
    u128 quotient = 0;
    for (int shift = top_bit(n) - top_bit(by); shift >= 0; shift--) {
        if (by << shift > n) continue;
        n -= by << shift;
        quotient |= (u128)1 << shift;
    }
    *rest = n;
    return quotient;
}

static u128 magnitude(integer n) { return (u128)(n < 0 ? -n : n); }

static bool divided(enum op op, enum mode mode, enum type t, integer a, integer b, u128 *result) {
    if (b == 0) return false;
    u128 rest;
    integer quotient = divide(magnitude(a), magnitude(b), &rest);
    if ((a < 0) != (b < 0)) quotient = -quotient;
    if (!integer_result(mode, t, quotient, result)) return false;
    if (op == op_Rem) *result = to_bits(t, a < 0 ? -(integer)rest : (integer)rest);
    return true;
}

static bool shift_amount(enum mode mode, int width, integer amount, int *result) {
    if (mode == mode_Strict && (amount < 0 || amount >= width)) return false;
    int rest = (int)(amount % width);
    *result = rest < 0 ? rest + width : rest;
    return true;
}

static product carryless(u128 a, u128 b) {
    product sum = 0;
    for (int i = 0; i < 128; i++) if (b >> i & 1) sum ^= (product)a << i;
    return sum;
}

static u128 deposited(u128 bits, u128 mask) {
    u128 result = 0;
    for (int i = 0; i < 128; i++) {
        if (!(mask >> i & 1)) continue;
        result |= (bits & 1) << i;
        bits >>= 1;
    }
    return result;
}

static u128 extracted(u128 bits, u128 mask) {
    u128 result = 0;
    int count = 0;
    for (int i = 0; i < 128; i++) if (mask >> i & 1) result |= (bits >> i & 1) << count++;
    return result;
}

static bool compares(enum op op, bool is_less, bool is_equal, bool is_greater) {
    switch (op) {
    case op_Eq: return is_equal;
    case op_Ne: return !is_equal;
    case op_Lt: return is_less;
    case op_Le: return is_less || is_equal;
    case op_Gt: return is_greater;
    default: assert(op == op_Ge); return is_greater || is_equal;
    }
}

static bool integer_unary(const struct row *row, u128 bits, u128 *result) {
    enum type t = row->operands[0];
    int size = width(t), count = 0;
    integer a = read_integer(t, bits);
    switch (row->op) {
    case op_Neg: return integer_result(mode_Strict, t, -a, result);
    case op_Abs: return integer_result(row->mode, t, a < 0 ? -a : a, result);
    case op_Not: *result = ~bits & ones(size); return true;
    case op_LeadingZeros: *result = (u128)(size - 1 - top_bit(bits)); return true;
    case op_TrailingZeros:
        while (count < size && !(bits >> count & 1)) count++;
        *result = (u128)count;
        return true;
    case op_CountOnes:
        for (; bits; bits &= bits - 1) count++;
        *result = (u128)count;
        return true;
    case op_SwapBytes:
        *result = 0;
        for (int i = 0; i < size; i += 8) *result |= (bits >> i & 0xff) << (size - 8 - i);
        return true;
    case op_ReverseBits:
        *result = 0;
        for (int i = 0; i < size; i++) *result |= (bits >> i & 1) << (size - 1 - i);
        return true;
    default: abort();
    }
}

static bool integer_binary(const struct row *row, u128 x, u128 y, u128 *result) {
    enum type t = row->operands[0];
    integer a = read_integer(t, x), b = read_integer(row->operands[1], y);
    int size = width(t), amount;
    switch (row->op) {
    case op_Add: return integer_result(row->mode, t, a + b, result);
    case op_Sub: return integer_result(row->mode, t, a - b, result);
    case op_Mul: return integer_result(row->mode, t, a * b, result);
    case op_Div: case op_Rem: return divided(row->op, row->mode, t, a, b, result);
    case op_Min: *result = b < a ? y : x; return true;
    case op_Max: *result = a < b ? y : x; return true;
    case op_BitAnd: *result = x & y; return true;
    case op_BitOr: *result = x | y; return true;
    case op_BitXor: *result = x ^ y; return true;
    case op_BitNand: *result = ~(x & y) & ones(size); return true;
    case op_Shl:
        if (!shift_amount(row->mode, size, b, &amount)) return false;
        *result = to_bits(t, a << amount);
        return true;
    case op_Shr:
        if (!shift_amount(row->mode, size, b, &amount)) return false;
        *result = to_bits(t, a >> amount);
        return true;
    case op_RotateLeft: case op_RotateRight:
        shift_amount(mode_Wrapping, size, row->op == op_RotateLeft ? b : -b, &amount);
        *result = (x << amount | (amount ? x >> (size - amount) : 0)) & ones(size);
        return true;
    case op_BitDeposit: *result = deposited(x, y); return true;
    case op_BitExtract: *result = extracted(x, y); return true;
    case op_CarrylessMul: *result = (u128)carryless(x, y) & ones(size); return true;
    case op_ThreeWay: *result = a < b ? 0xff : a > b; return true;
    case op_DivisionHolds: *result = 1; return b != 0;
    default: *result = compares(row->op, a < b, a == b, a > b); return true;
    }
}

// Gives both results.
static void wide(const struct row *row, const u128 *v, u128 *results) {
    enum type t = row->operands[0];
    integer a = read_integer(t, v[0]), b = read_integer(t, v[1]), n;
    if (row->op == op_WideningCarrylessMul) {
        product both = carryless(v[0], v[1]);
        results[0] = (u128)both & ones(width(t));
        results[1] = (u128)(both >> width(t));
        return;
    }
    integer third = row->operand_count > 2 ? read_integer(row->operands[2], v[2]) : 0;
    integer fourth = row->operand_count > 3 ? read_integer(row->operands[3], v[3]) : 0;
    switch (row->op) {
    case op_OverflowingAdd: n = a + b + third; break;
    case op_OverflowingSub: n = a - b - third; break;
    case op_OverflowingMul: n = a * b; break;
    default: assert(row->op == op_WideningMul); n = a * b + third + fourth; break;
    }
    results[0] = to_bits(t, n);
    results[1] = row->op == op_WideningMul ? to_bits(t, n >> width(t)) : !fits(t, n);
}

static bool funnel(const struct row *row, const u128 *v, u128 *result) {
    int size = width(row->operands[0]), amount;
    if (!shift_amount(mode_Strict, size, read_integer(row->operands[2], v[2]), &amount)) return false;
    product both = (product)v[0] << size | v[1];
    *result = (u128)(both >> (row->op == op_FunnelShl ? size - amount : amount)) & ones(size);
    return true;
}

// ---- Floats, by their bits. A NaN that has none is the usual one.

struct format { int size, fraction, bias; u64 sign, infinity, nan; };

static const struct format binary32 = {32, 23, 127, 1u << 31, 0x7f800000, 0x7fc00000};
static const struct format binary64 = {64, 52, 1023, 1ull << 63, 0x7ff0000000000000, 0x7ff8000000000000};

static const struct format *format_of(enum type t) { return is_binary32(t) ? &binary32 : &binary64; }
static bool is_nan(const struct format *f, u64 bits) { return (bits & ~f->sign) > f->infinity; }
static u64 canonical(const struct format *f, u64 bits) { return is_nan(f, bits) ? f->nan : bits; }

static float as_float(u64 bits) { uint32_t half = (uint32_t)bits; float x; memcpy(&x, &half, sizeof x); return x; }
static double as_double(u64 bits) { double x; memcpy(&x, &bits, sizeof x); return x; }
static u64 float_bits(float x) { uint32_t bits; memcpy(&bits, &x, sizeof x); return bits; }
static u64 double_bits(double x) { u64 bits; memcpy(&bits, &x, sizeof x); return bits; }

static int exponent_of(const struct format *f, u64 bits) { return (int)((bits & ~f->sign) >> f->fraction); }

// The digits of a float without its sign, as an integer. The point is left of so many of them, or right of them if that is negative.
static u64 digits_of(const struct format *f, u64 bits, int *after_point) {
    u64 unit = (u64)1 << f->fraction, fraction = bits & (unit - 1);
    int exponent = exponent_of(f, bits);
    *after_point = f->bias + f->fraction - (exponent ? exponent : 1);
    return exponent ? unit | fraction : fraction;
}

// The float that is nearest to digits with the point at this place, and the even one of two that are equally near.
static u64 rounded(const struct format *f, bool is_negative, u128 digits, int after_point) {
    u64 sign = is_negative ? f->sign : 0;
    if (digits == 0) return sign;
    int power = top_bit(digits) - after_point, smallest = 1 - f->bias;
    if (power > f->bias) return sign | f->infinity;
    // How many of the lowest digits the format has no room for. Below its smallest normal number it has less room.
    int extra = (power < smallest ? smallest : power) - f->fraction + after_point;
    u128 kept = extra > 127 ? 0 : extra > 0 ? digits >> extra : digits << -extra;
    if (extra > 0 && extra <= 128) {
        u128 half = (u128)1 << (extra - 1), rest = digits & (half - 1), is_half = digits & half;
        if (is_half && (rest || kept & 1)) kept++;
    }
    // A normal number's first digit makes the exponent one larger, and so does a carry.
    u64 exponent = power < smallest ? 0 : (u64)(power + f->bias - 1);
    return sign | ((exponent << f->fraction) + (u64)kept);
}

static u64 nearest(const struct format *f, integer n) { return rounded(f, n < 0, magnitude(n), 0); }

// The nearest float of another format.
static u64 converted(const struct format *from, const struct format *to, u64 bits) {
    bool is_negative = bits & from->sign;
    if (is_nan(from, bits)) return to->nan;
    if ((bits & ~from->sign) == from->infinity) return (is_negative ? to->sign : 0) | to->infinity;
    int after_point;
    u64 digits = digits_of(from, bits, &after_point);
    return rounded(to, is_negative, digits, after_point);
}

// Drops the fraction, and tells whether there was none. What is out of the range of every type gives some number that is too.
static integer truncated(const struct format *f, u64 bits, bool *is_whole) {
    int after_point;
    integer digits = digits_of(f, bits, &after_point), n;
    if (after_point <= 0) n = digits << (after_point < -200 ? 200 : -after_point);
    else n = after_point < 64 ? digits >> after_point : 0;
    *is_whole = after_point <= 0 || (after_point < 64 ? n << after_point == digits : digits == 0);
    return bits & f->sign ? -n : n;
}

static u64 to_whole(const struct format *f, enum way way, u64 bits) {
    int after_point;
    u64 digits = digits_of(f, bits, &after_point);
    if (after_point <= 0 || digits == 0) return bits;
    // Below a quarter, all that counts is that it isn't 0.
    if (after_point > f->fraction + 2) { digits = 1; after_point = f->fraction + 2; }
    u64 whole = digits >> after_point, half = (u64)1 << (after_point - 1), rest = digits & (2 * half - 1);
    bool goes_up;
    switch (way) {
    case way_TowardZero: goes_up = false; break;
    case way_TowardNegative: goes_up = rest && bits & f->sign; break;
    case way_TowardPositive: goes_up = rest && !(bits & f->sign); break;
    case way_TiesAway: goes_up = rest >= half; break;
    default: assert(way == way_TiesEven); goes_up = rest > half || (rest == half && whole & 1); break;
    }
    return (bits & f->sign) | nearest(f, whole + goes_up);
}

static int order(const struct format *f, u64 a, u64 b) {
    int64_t x = (int64_t)(a & ~f->sign), y = (int64_t)(b & ~f->sign);
    if (a & f->sign) x = -x;
    if (b & f->sign) y = -y;
    return (x > y) - (x < y);
}

static u64 extreme(const struct format *f, bool wants_least, u64 a, u64 b) {
    if (is_nan(f, a) || is_nan(f, b)) return f->nan;
    int own = order(f, a, b);
    bool is_less = own < 0 || (own == 0 && a & f->sign);
    return is_less == wants_least ? a : b;
}

// An operator on two or three floats that has to round.
#define ARITHMETIC(name, type, read, write, remainder, root, fused)                                                             \
    static u64 name(enum op op, u64 x, u64 y, u64 z) {                                                                          \
        type a = read(x), b = read(y), c = read(z);                                                                             \
        /* So that no two operators can become one. */                                                                          \
        volatile type product = a * b;                                                                                          \
        switch (op) {                                                                                                           \
        case op_Add: return write(a + b);                                                                                       \
        case op_Sub: return write(a - b);                                                                                       \
        case op_Mul: return write(product);                                                                                     \
        case op_Div: return write(a / b);                                                                                       \
        case op_Rem: return write(remainder(a, b));                                                                             \
        case op_Sqrt: return write(root(a));                                                                                    \
        case op_MulAdd: return write(fused(a, b, c));                                                                           \
        case op_MulThenAdd: return write(product + c);                                                                          \
        case op_MulThenSub: return write(product - c);                                                                          \
        case op_SubOfMul: return write(c - product);                                                                            \
        case op_ErrorOfMul: return write(fused(a, b, -product));                                                                \
        default: abort();                                                                                                       \
        }                                                                                                                       \
    }
ARITHMETIC(compute_float, float, as_float, float_bits, fmodf, sqrtf, fmaf)
ARITHMETIC(compute_double, double, as_double, double_bits, fmod, sqrt, fma)

// Arithmetic that gives a NaN as a plain float has no result, unless its mode chooses the bits.
static bool float_result(const struct row *row, u64 bits, u128 *result) {
    const struct format *f = format_of(row->results[0]);
    bool needs_bits = row->after == after_none && !is_maybe(row->results[0]) && row->mode != mode_AnyNan;
    if (is_nan(f, bits) && needs_bits) return false;
    *result = canonical(f, bits);
    return true;
}

static bool float_operator(const struct row *row, const u128 *v, u128 *result) {
    enum type t = row->operands[0];
    const struct format *f = format_of(t);
    u64 a = (u64)v[0], b = (u64)v[1], c = (u64)v[2];
    switch (row->op) {
    // These keep or give certain bits.
    case op_Neg: *result = a ^ f->sign; break;
    case op_Abs: *result = a & ~f->sign; break;
    case op_CopySign: *result = (a & ~f->sign) | (b & f->sign); break;
    case op_Canonical: case op_ChooseBits: *result = canonical(f, a); return true;
    case op_IsNan: *result = is_nan(f, a); return true;
    case op_Eq: case op_Ne: case op_Lt: case op_Le: case op_Gt: case op_Ge: {
        bool has_order = !is_nan(f, a) && !is_nan(f, b);
        int own = order(f, a, b);
        *result = compares(row->op, has_order && own < 0, has_order && own == 0, has_order && own > 0);
        return true;
    }
    // These round to an exact number, or give one of the operands.
    case op_ToWhole: return float_result(row, is_nan(f, a) ? a : to_whole(f, row->way, a), result);
    case op_Min: return float_result(row, is_nan(f, a) || (!is_nan(f, b) && order(f, b, a) < 0) ? b : a, result);
    case op_Max: return float_result(row, is_nan(f, a) || (!is_nan(f, b) && order(f, a, b) < 0) ? b : a, result);
    case op_Minimum: return float_result(row, extreme(f, true, a, b), result);
    case op_Maximum: return float_result(row, extreme(f, false, a, b), result);
    default: return float_result(row, f == &binary32 ? compute_float(row->op, a, b, c) : compute_double(row->op, a, b, c), result);
    }
    if (is_maybe(t)) *result = canonical(f, (u64)*result);
    return true;
}

// ---- Casts

static bool cast_float(const struct row *row, u64 bits, u128 *result) {
    enum type to = row->results[0];
    const struct format *f = format_of(row->operands[0]);
    if (row->op == op_BitCast) { *result = bits; return true; }
    if (is_float(to)) {
        u64 other = converted(f, format_of(to), bits);
        // This cast loses nothing, and takes no NaN.
        if (row->op == op_Cast && (is_nan(f, bits) || converted(format_of(to), f, other) != bits)) return false;
        return float_result(row, other, result);
    }
    if (is_nan(f, bits)) { *result = 0; return row->op == op_SaturatingCast; }
    bool is_whole;
    integer n = truncated(f, bits, &is_whole);
    if (row->op == op_Cast) {
        bool is_exact = is_whole && !(n == 0 && bits & f->sign) && magnitude(n) <= (u128)1 << (f->fraction + 1);
        if (!is_exact) return false;
    }
    return integer_result(row->op == op_SaturatingCast ? mode_Saturating : mode_Strict, to, n, result);
}

static bool cast_integer(const struct row *row, u128 bits, u128 *result) {
    enum type to = row->results[0];
    integer n = read_integer(row->operands[0], bits);
    if (row->op == op_BitCast) { *result = bits; return true; }
    if (is_float(to)) {
        const struct format *f = format_of(to);
        if (row->op == op_Cast && magnitude(n) > (u128)1 << (f->fraction + 1)) return false;
        *result = nearest(f, n);
        return true;
    }
    enum mode mode = row->op == op_Cast ? mode_Strict : row->op == op_SaturatingCast ? mode_Saturating : mode_Wrapping;
    return integer_result(mode, to, n, result);
}

// ---- A case

static bool compute(const struct row *row, const u128 *given, u128 *results) {
    u128 v[4] = {0};
    for (int i = 0; i < row->operand_count; i++) v[i] = is_maybe(row->operands[i]) ? canonical(format_of(row->operands[i]), (u64)given[i]) : given[i];
    enum type t = row->operands[0];
    switch (row->op) {
    case op_OverflowingAdd: case op_OverflowingSub: case op_OverflowingMul: case op_WideningMul: case op_WideningCarrylessMul:
        wide(row, v, results);
        return true;
    case op_FunnelShl: case op_FunnelShr: return funnel(row, v, results);
    case op_Select: *results = v[0] ? v[1] : v[2]; return true;
    case op_Cast: case op_TruncatingCast: case op_SaturatingCast: case op_BitCast: case op_RoundingCast:
        return is_float(t) ? cast_float(row, (u64)v[0], results) : cast_integer(row, v[0], results);
    default:
        if (is_float(t)) return float_operator(row, v, results);
        return row->operand_count == 1 ? integer_unary(row, v[0], results) : integer_binary(row, v[0], v[1], results);
    }
}

// Gives how many words there are, or 0 if there is no result.
static int words_of(const struct row *row, const u128 *given, u64 *words, bool *has_nan) {
    u128 results[2];
    if (!compute(row, given, results)) return 0;
    if (row->after != after_none) {
        const struct format *f = format_of(row->operands[0]);
        if (row->after == after_IsNan) results[0] = is_nan(f, (u64)results[0]);
    }
    int count = 0;
    for (int i = 0; i < row->result_count; i++) {
        enum type t = row->results[i];
        if (is_float(t)) *has_nan |= is_nan(format_of(t), (u64)results[i]);
        u128 bits = is_float(t) ? results[i] : (u128)read_integer(t, results[i]);
        words[count++] = (u64)bits;
        if (width(t) == 128) words[count++] = (u64)(bits >> 64);
    }
    return count;
}

// ---- The plan

struct list { u64 count; const u64 *values; };

// As `Printing` in `rows/src/program.rt`.
enum printing { PRINT_CHUNKS, PRINT_GROUPS, PRINT_CASES };

enum { GROUP_BITS = 16 };

struct state {
    FILE *records;
    enum printing printing;
    u64 group;
    u64 hash, number, defined, nans;
};

static void print(struct state *state, u64 first, u64 second) { fwrite((u64[]){first, second}, 8, 2, state->records); }

static void use_case(struct state *state, const struct row *row, const u128 *given) {
    u64 words[4];
    bool has_nan = false;
    int count = words_of(row, given, words, &has_nan);
    state->defined += count > 0;
    state->nans += has_nan;
    for (int i = 0; i < count; i++) {
        if (state->printing == PRINT_CASES && state->number >> GROUP_BITS == state->group) print(state, state->number, words[i]);
        u64 hash = state->hash << 23 | state->hash >> 41;
        state->hash = (hash + words[i]) * 0x9e3779b97f4a7c15;
    }
    state->number++;
    bool ends_group = state->number % (1 << GROUP_BITS) == 0;
    if (state->printing == PRINT_GROUPS && ends_group) print(state, (state->number >> GROUP_BITS) - 1, state->hash);
}

static u128 value_at(const struct list *list, u64 place) {
    assert(place < list->count);
    return (u128)list->values[2 * place + 1] << 64 | list->values[2 * place];
}

static void cross(struct state *state, const struct row *row, const struct list *const *lists, int operand, u128 *given) {
    if (operand == row->operand_count) { use_case(state, row, given); return; }
    for (u64 i = 0; i < lists[operand]->count; i++) {
        given[operand] = value_at(lists[operand], i);
        cross(state, row, lists, operand + 1, given);
    }
}

enum { ORDER_CROSSED, ORDER_PAIRED, ORDER_SWEPT };

struct segment { u64 id, row, chunks, order, start, end, list_count; };

static void run_chunk(struct state *state, const struct segment *segment, const struct list *const *lists, u64 chunk) {
    const struct row *row = &rows[segment->row];
    u128 given[4] = {0};
    state->hash = state->number = 0;
    if (segment->order == ORDER_CROSSED) cross(state, row, lists, 0, given);
    else for (u64 i = segment->start; i < segment->end; i++) {
        if (segment->order == ORDER_SWEPT) given[0] = (uint32_t)(chunk * segment->end + i) * 0x9e3779b1u;
        else for (int j = 0; j < row->operand_count; j++) given[j] = value_at(lists[j], i);
        use_case(state, row, given);
    }
    if (state->printing == PRINT_CHUNKS) print(state, segment->id + chunk, state->hash);
    if (state->printing == PRINT_GROUPS) print(state, state->number, state->hash);
}

static const u64 *read_plan(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file || fseek(file, 0, SEEK_END)) { perror(path); exit(1); }
    size_t size = (size_t)ftell(file);
    rewind(file);
    u64 *words = malloc(size);
    if (!words || fread(words, 1, size, file) != size) { perror(path); exit(1); }
    fclose(file);
    return words;
}

int main(int argc, char **argv) {
    if (argc < 3 || argc > 5) { fputs("usage: twin PLAN RECORDS [CHUNK [GROUP]]\n", stderr); return 2; }
    const u64 *plan = read_plan(argv[1]);
    struct state state = {.records = fopen(argv[2], "wb"), .printing = (enum printing)(argc - 3)};
    if (argc == 5) state.group = strtoull(argv[4], NULL, 10);
    if (!state.records) { perror(argv[2]); return 1; }

    u64 list_count = *plan++;
    struct list *lists = calloc(list_count + 1, sizeof *lists);
    if (!lists) { perror("calloc"); return 1; }
    for (u64 i = 0; i < list_count; i++) {
        lists[i] = (struct list){plan[0], plan + 1};
        plan += 1 + 2 * plan[0];
    }
    u64 cases = 0;
    for (u64 left = *plan++; left > 0; left--) {
        struct segment segment;
        memcpy(&segment, plan, sizeof segment);
        plan += sizeof segment / sizeof *plan;
        const struct list *own[4] = {0};
        for (u64 i = 0; i < segment.list_count; i++) own[i] = &lists[*plan++];
        u64 first = argc > 3 ? strtoull(argv[3], NULL, 10) : 0, end = argc > 3 ? first + 1 : segment.chunks;
        for (u64 chunk = first; chunk < end; chunk++) {
            run_chunk(&state, &segment, own, chunk);
            cases += state.number;
        }
    }
    printf("{\"cases\":%llu,\"defined\":%llu,\"nans\":%llu}\n", (unsigned long long)cases, (unsigned long long)state.defined, (unsigned long long)state.nans);
    if (fclose(state.records)) { perror(argv[2]); return 1; }
}
