// Takes a struct of each size that the frameworks pass by value, and gives it back changed. A field that arrives in another place comes
// back as another number.

#include <stdint.h>

struct two_floats { double x, y; };
struct four_floats { double x, y, width, height; };
struct bytes_16 { uint64_t a, b; };
struct bytes_24 { uint64_t a, b, c; };
struct bytes_32 { uint64_t a, b, c, d; };
struct bytes_48 { uint64_t a, b, c, d, e, f; };

// The number before each struct takes a register, as the receiver of a message does.

struct two_floats echo_two_floats(int32_t by, struct two_floats it) {
    return (struct two_floats){it.y * by, it.x - by};
}

struct four_floats echo_four_floats(int32_t by, struct four_floats it) {
    return (struct four_floats){it.height * by, it.width - by, it.y * by, it.x - by};
}

struct bytes_16 echo_16(int32_t by, struct bytes_16 it) {
    return (struct bytes_16){it.b * by, it.a - by};
}

struct bytes_24 echo_24(int32_t by, struct bytes_24 it) {
    return (struct bytes_24){it.c * by, it.b - by, it.a * by};
}

struct bytes_32 echo_32(int32_t by, struct bytes_32 it) {
    return (struct bytes_32){it.d * by, it.c - by, it.b * by, it.a - by};
}

struct bytes_48 echo_48(int32_t by, struct bytes_48 it) {
    return (struct bytes_48){it.f * by, it.e - by, it.d * by, it.c - by, it.b * by, it.a - by};
}

// Calls a function of the program, so that a crash report has frames of C between those of the program.
uint32_t call_back(uint32_t (*function)(uint32_t), uint32_t value) {
    return function(value) + 1;
}
