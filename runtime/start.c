// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

// The process's `main`, and the program's arguments.

#include "runtime.h"

#include <crt_externs.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>

static char *copy_list(char **from, uintptr_t **list, char *text) {
    for (; *from; from++) {
        *(*list)++ = (uintptr_t)text;
        text = stpcpy(text, *from) + 1;
    }
    *(*list)++ = 0;
    return text;
}

static void record_inputs(char **args, char **env) {
    size_t count = 2, bytes = 0;
    for (char **p = args; *p; p++) count++, bytes += strlen(*p) + 1;
    for (char **p = env; *p; p++) count++, bytes += strlen(*p) + 1;
    uintptr_t *list = malloc(count * 8 + bytes + 1);
    if (!list) rattle_abort(HEAP_OVERFLOWED);
    char *text = (char *)(list + count);
    rattle_input_bounds[0] = (uintptr_t)text;
    rattle_input_bounds[3] = (uintptr_t)list;
    text = copy_list(args, &list, text);
    rattle_input_bounds[1] = (uintptr_t)text;
    rattle_input_bounds[4] = (uintptr_t)list;
    text = copy_list(env, &list, text);
    rattle_input_bounds[2] = (uintptr_t)text;
    rattle_input_bounds[5] = (uintptr_t)list;
}

// The program runs on the process's first thread, since AppKit works on no other. The linker decides how large that
// one's stack is, with `-stack_size`.
int main(int argc, char **argv) {
    (void)argc;
    // The list that macOS passes to `main` is the one that the process began with. C's constructors may have made another, and
    // `clearenv` as other systems have it leaves none.
    char **env = *_NSGetEnviron(), *none = NULL;
    struct fault_stack own;
    // Writing to a closed pipe then gives an error, where it would have killed the process.
    signal(SIGPIPE, SIG_IGN);
    rattle_catch_overflows();
    rattle_watch_stack(&own);
    record_inputs(argv, env ? env : &none);
    rattle_begin_main();
    exit(rattle_main());
}
