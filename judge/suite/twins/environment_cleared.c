// The twin of `tests/ffi/environment/cleared.c` for macOS, which has no `clearenv`. This one leaves no list at all, as glibc's may. The
// judge puts the official file beside this one.

#include <crt_externs.h>
#include <stddef.h>

static int clearenv(void) {
    *_NSGetEnviron() = NULL;
    return 0;
}

#include "cleared.c"
