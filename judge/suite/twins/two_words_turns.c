// The twin of `tests/ffi/two_words/turns.c` for macOS, which declares coroutines only with this definition, and has marked them as
// old. The judge puts the official file beside this one.

#define _XOPEN_SOURCE 700
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

#include "turns.c"
