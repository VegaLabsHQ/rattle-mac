// What stands in for the instructions that `llubi` of LLVM 23.1.1 can't read, and for one that it reads wrongly. Each does what the
// LLVM Language Reference says of the instruction. `standins.ts` has the modules call these.
//
// This is compiled to IR and interpreted with the program. It uses no float function, since clang would make the same instruction of
// it again.

#include <stdint.h>
#include <string.h>

_Noreturn void exit(int);

// What a program ends with if it makes more pointers numbers than there is room for here. No program of the generator uses it.
#define NO_ROOM 97

// ---- Pointers that are made of numbers

// `inttoptr` gives a pointer that may go wherever a pointer went that was made a number before. `llubi` forgets this once such a
// pointer has been in memory, and then calls each use undefined. So this gives a pointer that was made a number itself.

#define PLACES 32768

static struct { uint64_t address; char *pointer; } exposed[PLACES];
static int exposed_count;

static int place_of(uint64_t address) {
    int at = (int)((address * 0x9e3779b97f4a7c15) >> 49);
    while (exposed[at].pointer && exposed[at].address != address) at = (at + 1) % PLACES;
    return at;
}

uint64_t standin_ptrtoint(char *pointer) {
    uint64_t address = (uint64_t)pointer;
    if (!address) return 0;
    int at = place_of(address);
    if (!exposed[at].pointer && ++exposed_count == PLACES) exit(NO_ROOM);
    exposed[at].address = address;
    // Another object may be there now.
    exposed[at].pointer = pointer;
    return address;
}

char *standin_inttoptr(uint64_t address) {
    if (!address) return 0;
    int same = place_of(address);
    if (exposed[same].pointer) return exposed[same].pointer;
    // It is that of the object that starts below, so far as anyone can know.
    int nearest = -1;
    for (int i = 0; i < PLACES; i++) {
        if (exposed[i].pointer && exposed[i].address < address && (nearest < 0 || exposed[i].address > exposed[nearest].address)) nearest = i;
    }
    return nearest < 0 ? (char *)address : exposed[nearest].pointer + (address - exposed[nearest].address);
}

// ---- Rounding

#define FLOAT(type, bits_type, name, suffix, fraction_bits, bias, sign) \
    static bits_type bits_##suffix(type x) { bits_type b; memcpy(&b, &x, sizeof b); return b; } \
    static type from_##suffix(bits_type b) { type x; memcpy(&x, &b, sizeof x); return x; } \
    static type one_like_##suffix(type x) { return bits_##suffix(x) & sign ? (type)-1 : (type)1; } \
    type standin_trunc_##suffix(type x) { \
        bits_type b = bits_##suffix(x); \
        int exponent = (int)((b & ~sign) >> fraction_bits) - bias; \
        if (exponent >= fraction_bits) return x == x ? x : x + x; \
        if (exponent < 0) return from_##suffix(b & sign); \
        return from_##suffix(b & ~(((bits_type)1 << (fraction_bits - exponent)) - 1)); \
    } \
    type standin_floor_##suffix(type x) { type t = standin_trunc_##suffix(x); return t > x ? t - 1 : t; } \
    type standin_ceil_##suffix(type x) { type t = standin_trunc_##suffix(x); return t < x ? from_##suffix(bits_##suffix(t + 1) | (bits_##suffix(x) & sign)) : t; } \
    static type fraction_##suffix(type x, type t) { return from_##suffix(bits_##suffix(x - t) & ~sign); } \
    type standin_round_##suffix(type x) { \
        type t = standin_trunc_##suffix(x); \
        return t != x && fraction_##suffix(x, t) >= (type)0.5 ? t + one_like_##suffix(x) : t; \
    } \
    type standin_roundeven_##suffix(type x) { \
        type t = standin_trunc_##suffix(x); \
        if (t == x || x != x) return t; \
        type fraction = fraction_##suffix(x, t); \
        int is_odd = standin_trunc_##suffix(t / 2) * 2 != t; \
        return fraction > (type)0.5 || (fraction == (type)0.5 && is_odd) ? t + one_like_##suffix(x) : t; \
    }

FLOAT(float, uint32_t, float, f32, 23, 127, 0x80000000u)
FLOAT(double, uint64_t, double, f64, 52, 1023, 0x8000000000000000u)

// ---- Square roots

double standin_sqrt_f64(double x) {
    if (x != x || x == 0) return x + x;
    if (x < 0) return from_f64(0x7ff8000000000000);
    uint64_t b = bits_f64(x);
    int exponent = (int)(b >> 52) - 1075;
    uint64_t fraction = b & 0xfffffffffffff;
    if (b >> 52 == 0x7ff) return x;
    if (b >> 52 == 0) { exponent = -1074; while (!(fraction >> 52)) { fraction <<= 1; exponent--; } } else fraction |= (uint64_t)1 << 52;
    if (exponent & 1) { fraction <<= 1; exponent--; }
    // The root of this has 54 bits, which is one more than the result, and what is left over says on which side of a half it is.
    unsigned __int128 rest = (unsigned __int128)fraction << 54;
    uint64_t root = 0;
    for (int i = 53; i >= 0; i--) {
        unsigned __int128 more = ((unsigned __int128)root * 2 + ((uint64_t)1 << i)) << i;
        if (more <= rest) { rest -= more; root |= (uint64_t)1 << i; }
    }
    // A root is never exactly between two numbers.
    uint64_t rounded = (root >> 1) + (root & 1);
    // `rounded` is a number of 53 bits, or the next power of two, and then this adds one to the exponent.
    return from_f64(((uint64_t)((exponent - 54) / 2 + 1 + 1074) << 52) + rounded);
}

// A double has more than twice the bits of a float, so to round twice gives what to round once does.
float standin_sqrt_f32(float x) { return (float)standin_sqrt_f64(x); }

// ---- Products that stop at the largest number

// `translate` has these only for whole numbers, which have no bits after the point.

#define PRODUCT(type, own_unsigned, own_signed) \
    own_unsigned standin_umul_fix_sat_##type(own_unsigned a, own_unsigned b, int scale) { \
        own_unsigned all; \
        if (scale) __builtin_trap(); \
        return __builtin_mul_overflow(a, b, &all) ? (own_unsigned)~(own_unsigned)0 : all; \
    } \
    own_signed standin_smul_fix_sat_##type(own_signed a, own_signed b, int scale) { \
        if (scale) __builtin_trap(); \
        own_signed all, most = (own_signed)((own_unsigned)~(own_unsigned)0 >> 1); \
        return !__builtin_mul_overflow(a, b, &all) ? all : (a < 0) == (b < 0) ? most : (own_signed)(-most - 1); \
    }

PRODUCT(i8, uint8_t, int8_t)
PRODUCT(i16, uint16_t, int16_t)
PRODUCT(i32, uint32_t, int32_t)
PRODUCT(i64, uint64_t, int64_t)
PRODUCT(i128, unsigned __int128, __int128)

// ---- NEON

typedef uint8_t bytes __attribute__((vector_size(16)));

bytes standin_tbl1_v16i8(bytes table, bytes places) {
    bytes result;
    for (int i = 0; i < 16; i++) result[i] = places[i] < 16 ? table[places[i]] : 0;
    return result;
}
