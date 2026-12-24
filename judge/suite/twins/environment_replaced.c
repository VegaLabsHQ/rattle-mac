// The twin of `tests/ffi/environment/replaced.c` for macOS, which has no `clearenv`. Its `setenv` needs a list that it can add to, so
// this one leaves an empty list. The judge puts the official file beside this one.

#include <crt_externs.h>
#include <stddef.h>

static int clearenv(void) {
    static char *none = NULL;
    *_NSGetEnviron() = &none;
    return 0;
}

#include "replaced.c"
