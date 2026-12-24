// Is linked into each program that the judge of sources compares, with rustc and with our compiler. It ends a program that has failed
// with the status that a shell gives for its signal, since macOS would write a crash report otherwise, which takes longer than the
// program. It also stops a program that starts threads without end, before those are too many for this computer.

#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <unistd.h>

// The cases of `threads.rt` have up to 80 at once. macOS lets a process have 6144.
#define MOST_THREADS 256
// No signal gives this status, and no case exits with it. `cases.c` knows it.
#define TOO_MANY_THREADS 99

static void end(int number) { _exit(128 + number); }

typedef int create_thread(pthread_t *, const pthread_attr_t *, void *(*)(void *), void *);
static create_thread *system_create;
static _Atomic int thread_count;

struct start { void *(*run)(void *); void *argument; };

static void *run_counted(void *p) {
    struct start start = *(struct start *)p;
    free(p);
    void *result = start.run(start.argument);
    atomic_fetch_sub(&thread_count, 1);
    return result;
}

// The program calls this in place of the system's.
int pthread_create(pthread_t *thread, const pthread_attr_t *attributes, void *(*run)(void *), void *argument) {
    if (atomic_fetch_add(&thread_count, 1) >= MOST_THREADS) _exit(TOO_MANY_THREADS);
    struct start *start = malloc(sizeof *start);
    if (!start) return ENOMEM;
    *start = (struct start){run, argument};
    int failed = system_create(thread, attributes, run_counted, start);
    if (failed) { free(start); atomic_fetch_sub(&thread_count, 1); }
    return failed;
}

__attribute__((constructor)) static void prepare(void) {
    system_create = (create_thread *)dlsym(RTLD_NEXT, "pthread_create");
    // A panic of our compiler, an overflow of the stack there, and the end of a panic of rustc's.
    static const int numbers[] = {SIGILL, SIGTRAP, SIGABRT};
    for (size_t i = 0; i < sizeof numbers / sizeof *numbers; i++) {
        struct sigaction action = {.sa_handler = end, .sa_flags = SA_ONSTACK};
        if (sigaction(numbers[i], &action, NULL)) _exit(TOO_MANY_THREADS);
    }
}
