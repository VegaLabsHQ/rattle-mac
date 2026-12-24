// Tests of how a program starts and ends.

#include "test.h"

#include <pthread.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>

TEST(first_thread) {
    IS(pthread_main_np(), 1);
    // The linker's `-stack_size`, which the runtime has to know to tell an overflow.
    IS(pthread_get_stacksize_np(pthread_self()), 64 << 20);
    IS(rattle_sys_gettid(), rattle_sys_getpid());
}

// C's constructors run before `main`. The program gets the environment that they leave.
__attribute__((constructor)) static void add_variable(void) { setenv("RUNTIME_TEST_EARLY", "yes", 1); }

// `test.ts` runs this with two more arguments, and with one variable that it knows.
TEST(inputs) {
    char *text = (char *)rattle_input_bounds[0], *variables = (char *)rattle_input_bounds[1], *end = (char *)rattle_input_bounds[2];
    char **arguments = (char **)rattle_input_bounds[3], **places = (char **)rattle_input_bounds[4], **last = (char **)rattle_input_bounds[5];
    IS(places - arguments, 5);
    HOLDS(arguments[0] == text && !arguments[4]);
    IS(strcmp(arguments[1], "inputs"), 0);
    IS(strcmp(arguments[2], ""), 0);
    IS(strcmp(arguments[3], "two words"), 0);
    HOLDS(arguments[3] + sizeof "two words" == variables);
    HOLDS(places[0] == variables && !last[-1]);
    int found = 0, early = 0;
    for (char **p = places; *p; p++) {
        found += !strcmp(*p, "RUNTIME_TEST=a=b");
        early += !strcmp(*p, "RUNTIME_TEST_EARLY=yes");
        char *next = *p + strlen(*p) + 1;
        HOLDS(next == (p[1] ? p[1] : end));
    }
    IS(found, 1);
    IS(early, 1);
}

TEST(exit_code) { rattle_sys_exit_group(42); }

// The compiler leaves out what it can see isn't used of a local array, and it can't see what this holds.
static volatile size_t zero;
static char *deepest;

// Each call has a frame of about 2 KiB, and does something after the next one. A larger one gets clang's check of the
// stack, which faults while there is still some stack left. ThreadSanitizer's own list of calls has room for 65,536, and
// it doesn't check that.
__attribute__((noinline)) static int recurse(int depth) {
    volatile char frame[2000];
    frame[zero] = (char)depth;
    deepest = (char *)frame;
    return depth ? recurse(depth - 1) + frame[zero] : 0;
}

TEST(deep_stack) {
    recurse(48 << 20 >> 11);
    HOLDS((char *)pthread_get_stackaddr_np(pthread_self()) - deepest > 48 << 20);
}
TEST(stack_overflow) { recurse(1 << 30); }

static _Atomic uint32_t never;
static void overflow(void *p) { (void)p; recurse(1 << 30); }
static void sleep_forever(void) { for (;;) rattle_wait((uint32_t *)&never, 0, 0, 0); }
TEST(thread_stack_overflow) { IS(rattle_spawn(overflow, NULL, 2 << 20), 1); sleep_forever(); }

// A frame that is larger than the guard page may touch its far end first, which is below that page. clang and `translate`
// have a large frame touch each of its pages in turn, but not every library that a program calls was built that way.
TEST(large_frame_overflow) {
    char *end = (char *)pthread_get_stackaddr_np(pthread_self()) - pthread_get_stacksize_np(pthread_self());
    *(volatile char *)(end - 200000) = 1;
}

TEST(panic) { rattle_abort(PANICKED); }
TEST(heap_overflow) { rattle_abort(HEAP_OVERFLOWED); }
TEST(large_type) { rattle_abort(TYPE_TOO_LARGE); }
TEST(many_tables) { rattle_abort(TOO_MANY_TABLES); }

static void block_all(void) {
    sigset_t all;
    sigfillset(&all);
    IS(pthread_sigmask(SIG_BLOCK, &all, NULL), 0);
}
TEST(blocked_panic) { block_all(); rattle_abort(PANICKED); }
TEST(blocked_heap_overflow) { block_all(); rattle_abort(HEAP_OVERFLOWED); }
TEST(wild_pointer) { *(volatile int *)16 = 1; }

TEST(broken_pipe) {
    int ends[2];
    IS(rattle_sys_pipe2(AT(ends), 0), 0);
    IS(rattle_sys_close(ends[0]), 0);
    IS(rattle_sys_write(ends[1], AT("a"), 1), -32 /* EPIPE */);
}
