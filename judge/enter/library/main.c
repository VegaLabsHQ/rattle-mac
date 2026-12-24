// Has two threads make the first calls of a library at once, and looks at what the library leaves alone.

#include "region.h"

#include <signal.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

uint64_t triangle(uint64_t count);
size_t argument_count(void);
size_t variable_count(void);
uint64_t descend(uint64_t depth);
void keep(uint64_t number);
size_t drops(void);

// The library has functions with these names too, which nobody can see from here.
void rattle_abort(int kind) { (void)kind; _exit(90); }
uint32_t use_stack(uint32_t pages) { return pages; }

static _Atomic int waiting = 2;

static void *call_first(void *unused) {
    (void)unused;
    waiting--;
    while (waiting) {}
    uintptr_t mistakes = argument_count() != 0;
    mistakes += variable_count() != 0;
    mistakes += triangle(1000) != 500500;
    keep(1);
    // A library has no handler that would need a stack of its own.
    stack_t now;
    mistakes += sigaltstack(NULL, &now) || !(now.ss_flags & SS_DISABLE);
    return (void *)mistakes;
}

static _Bool is_untouched(int number) {
    struct sigaction action;
    return sigaction(number, NULL, &action) == 0 && action.sa_handler == SIG_DFL;
}

static void overflow(uint64_t depth) { descend(depth); }

// The process ends with its first thread, whose thread locals nobody drops.
static void at_exit(void) { _exit(drops() == 2 ? 0 : 7); }

int main(void) {
    pthread_t threads[2];
    for (int i = 0; i < 2; i++) if (pthread_create(&threads[i], NULL, call_first, NULL)) return 1;
    for (int i = 0; i < 2; i++) {
        void *mistakes;
        if (pthread_join(threads[i], &mistakes) || mistakes) return 2;
    }
    if (argument_count() != 0 || use_stack(3) != 3) return 3;
    if (!is_untouched(SIGPIPE) || !is_untouched(SIGSEGV) || !is_untouched(SIGBUS)) return 4;
    // Without a handler the system ends the process, and nothing is written below the guard.
    struct overflow it = end_overflow(start_overflow(overflow, 0, 0));
    if (it.status == -1 || !WIFSIGNALED(it.status) || it.changed != 0 || it.said[0] != 0) return 5;
    if (WTERMSIG(it.status) != SIGBUS && WTERMSIG(it.status) != SIGSEGV) return 6;
    // Each of the two threads dropped its own. The first `atexit` runs last, after what `exit` does for this thread.
    keep(100);
    atexit(at_exit);
    return 8;
}
