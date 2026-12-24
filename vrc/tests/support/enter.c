// What a library of the tests needs of the runtime.

#include <stdint.h>
#include <stdlib.h>

__attribute__((noreturn)) void rattle_abort(int kind) {
    (void)kind;
    abort();
}

uint64_t *rattle_enter(const void *program) {
    static uint64_t open_calls;
    (void)program;
    return &open_calls;
}
