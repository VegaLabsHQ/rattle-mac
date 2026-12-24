// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

// Ending in an abort, stacks that overflow, threads, sleeping and waking.

#include "runtime.h"

#include <os/os_sync_wait_on_address.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

// ---- Ending in an abort

// A blocked signal doesn't end the process: the instruction that raised it runs again, forever.
static void unblock(int number) {
    sigset_t one;
    sigemptyset(&one);
    sigaddset(&one, number);
    pthread_sigmask(SIG_UNBLOCK, &one, NULL);
}

// A panic has already printed its message, and ends with SIGILL as on x86-64. To run out of something ends with
// SIGTRAP, so that it can't be mistaken for a panic. This may run in a signal's handler, so it takes no locks.
void rattle_abort(int kind) {
    static const char *const messages[] = {
        [STACK_OVERFLOWED] = "fatal: the stack overflowed\n",
        [HEAP_OVERFLOWED] = "fatal: the heap overflowed\n",
        [TYPE_TOO_LARGE] = "fatal: a type is too large or too deep\n",
        [TOO_MANY_TABLES] = "fatal: too many tables\n",
    };
    if (kind > PANICKED && kind <= TOO_MANY_TABLES) {
        write(2, messages[kind], strlen(messages[kind]));
        unblock(SIGTRAP);
        __asm__ volatile("brk #1");
    }
    unblock(SIGILL);
    __asm__ volatile("udf #0");
    __builtin_unreachable();
}

// ---- Stacks that overflow

// A large frame may miss the guard page below a stack, by about its size.
#define MOST_MISSED (1 << 20)

static void on_fault(int number, siginfo_t *info, void *context) {
    (void)context;
    // This is right for the first thread too, whose size is the linker's.
    char *end = (char *)pthread_get_stackaddr_np(pthread_self()) - pthread_get_stacksize_np(pthread_self());
    char *at = info->si_addr;
    if (at < end && at >= end - MOST_MISSED) rattle_abort(STACK_OVERFLOWED);
    // Anything else is as it would have been, when the instruction runs again.
    signal(number, SIG_DFL);
}

static unsigned char is_catching;
int rattle_is_catching_overflows(void) { return is_catching; }

void rattle_catch_overflows(void) {
    is_catching = 1;
    struct sigaction action = {.sa_sigaction = on_fault, .sa_flags = SA_SIGINFO | SA_ONSTACK};
    // Which of the two it is depends on how the stack was made.
    sigaction(SIGSEGV, &action, NULL);
    sigaction(SIGBUS, &action, NULL);
}

// A thread takes over which signals are blocked from the one that starts it, so even one of ours may start with these blocked.
void rattle_unblock_faults(void) {
    unblock(SIGSEGV);
    unblock(SIGBUS);
}

void rattle_watch_stack(struct fault_stack *own) {
    rattle_unblock_faults();
    sigaltstack(&(stack_t){.ss_sp = own->bytes, .ss_size = sizeof own->bytes}, NULL);
}

int rattle_replace_stack(stack_t other) {
    // macOS checks the size of a stack even to disable it, though POSIX has it ignore that. Without one, nothing would change.
    if (other.ss_flags & SS_DISABLE) other.ss_size = sizeof(struct fault_stack);
    return !sigaltstack(&other, NULL);
}

// ---- Threads

// For a thread that names no size if `ulimit -s` sets none, as in the official compiler.
#define DEFAULT_STACK ((uint64_t)8 << 20)
// The least that a thread gets for its calls, whatever it asks for. The official compiler leaves this much for C below all that a
// thread has asked for (`DEFAULT_FOREIGN_STACK_BYTES`). Here only the guard page ends a stack, for C and for Rattle, so with more on
// top of each size a program would hide that it needs more than it says. Untouched stack takes no memory.
#define LEAST_STACK ((uint64_t)100 << 10)

struct start { void (*entry)(void *); void *argument; };

static void *run_thread(void *p) {
    struct start start = *(struct start *)p;
    free(p);
    struct fault_stack own;
    stack_t before;
    sigaltstack(NULL, &before);
    rattle_watch_stack(&own);
    rattle_begin_thread();
    start.entry(start.argument);
    rattle_end_thread();
    // What runs after this, like C's destructors, gets this part of the thread's stack for its own frames.
    rattle_replace_stack(before);
    return NULL;
}

// A shell sets this with `ulimit -s`, and it is 8 MiB if nobody does.
static uint64_t usual_stack(void) {
    struct rlimit limit;
    if (getrlimit(RLIMIT_STACK, &limit) || limit.rlim_cur == RLIM_INFINITY) return DEFAULT_STACK;
    return limit.rlim_cur;
}

unsigned char rattle_spawn(void (*entry)(void *), void *argument, uint64_t size) {
    if (size == 0) size = usual_stack();
    if (size < LEAST_STACK) size = LEAST_STACK;
    if (size > ADDRESS_SPACE) return 0;
    size = (size + sizeof(struct fault_stack) + HOST_PAGE - 1) & ~(HOST_PAGE - 1);
    struct start *start = malloc(sizeof *start);
    if (!start) return 0;
    *start = (struct start){entry, argument};
    pthread_attr_t attributes;
    pthread_attr_init(&attributes);
    pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED);
    pthread_t thread;
    int failed = pthread_attr_setstacksize(&attributes, size) || pthread_create(&thread, &attributes, run_thread, start);
    pthread_attr_destroy(&attributes);
    if (failed) free(start);
    return !failed;
}

// ---- Sleeping and waking

void rattle_wait(uint32_t *word, uint32_t expected, int has_timeout, uint64_t nanoseconds) {
    if (!has_timeout) os_sync_wait_on_address(word, expected, 4, OS_SYNC_WAIT_ON_ADDRESS_NONE);
    else if (nanoseconds == 0) sched_yield();
    else os_sync_wait_on_address_with_timeout(word, expected, 4, OS_SYNC_WAIT_ON_ADDRESS_NONE, OS_CLOCK_MACH_ABSOLUTE_TIME, nanoseconds);
}

void rattle_wake(uint32_t *word, uint32_t count) {
    // More than a few are as well woken together, since a wait may end for no reason.
    if (count > 8) { os_sync_wake_by_address_all(word, 4, OS_SYNC_WAKE_BY_ADDRESS_NONE); return; }
    // It fails once nobody is waiting.
    while (count-- > 0) if (os_sync_wake_by_address_any(word, 4, OS_SYNC_WAKE_BY_ADDRESS_NONE)) return;
}
