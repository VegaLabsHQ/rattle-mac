// Runs a function on a thread of C's until its stack is full, and looks at the memory below that. The judge of whole programs
// (`judge/enter`) includes this too.

#pragma once

#include <mach/mach.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

// From the lowest address: pages that nothing may touch, the guard, and the stack. A frame that steps over the guard is no
// larger than what is watched.
#define REGION_PAGE ((size_t)16384)
#define REGION_WATCHED ((size_t)512 << 10)
#define REGION_STACK ((size_t)2 << 20)
#define REGION_MARK 0xa5

struct overflow {
    // How the process of the thread ended, as `waitpid` has it, or -1 if there was none.
    int status;
    // How many of the watched bytes changed.
    size_t changed;
    // What it wrote to its standard error.
    char said[256];
};

// One that has been started, in a process of its own.
struct overflow_run { uint8_t *region; pid_t child; int said; };

struct region_body { void (*run)(uint64_t); uint64_t argument; };
static void *region_start(void *p) {
    struct region_body *body = p;
    body->run(body->argument);
    return NULL;
}

// Its child is -1 if it couldn't be started. The thread may start with all signals blocked, as those of a program do that has one
// thread for them.
static struct overflow_run start_overflow(void (*run)(uint64_t), uint64_t argument, int is_blocked) {
    struct overflow_run failed = {.child = -1};
    int ends[2];
    uint8_t *region = mmap(NULL, REGION_WATCHED + REGION_PAGE + REGION_STACK, PROT_READ | PROT_WRITE, MAP_ANON | MAP_SHARED, -1, 0);
    if (region == MAP_FAILED || pipe(ends)) return failed;
    memset(region, REGION_MARK, REGION_WATCHED);
    if (mprotect(region + REGION_WATCHED, REGION_PAGE, PROT_NONE)) return failed;
    pid_t child = fork();
    if (child == 0) {
        // It ends by a signal, of which macOS would write a crash report each time.
        task_set_exception_ports(mach_task_self(), EXC_MASK_CRASH, MACH_PORT_NULL, EXCEPTION_DEFAULT, THREAD_STATE_NONE);
        dup2(ends[1], 2);
        // It takes less than a second, also with a sanitizer. One that never ends has gone wrong.
        alarm(30);
        sigset_t all;
        sigfillset(&all);
        sigdelset(&all, SIGALRM);
        if (is_blocked) pthread_sigmask(SIG_BLOCK, &all, NULL);
        struct region_body body = {run, argument};
        pthread_attr_t attributes;
        pthread_t thread;
        pthread_attr_init(&attributes);
        if (pthread_attr_setstack(&attributes, region + REGION_WATCHED + REGION_PAGE, REGION_STACK)) _exit(100);
        if (pthread_create(&thread, &attributes, region_start, &body)) _exit(101);
        pthread_join(thread, NULL);
        _exit(102);
    }
    close(ends[1]);
    return (struct overflow_run){region, child, ends[0]};
}

static struct overflow end_overflow(struct overflow_run run) {
    struct overflow result = {.status = -1};
    if (run.child < 0) return result;
    size_t length = 0;
    for (ssize_t got; length < sizeof result.said - 1 && (got = read(run.said, result.said + length, sizeof result.said - 1 - length)) > 0;) length += (size_t)got;
    close(run.said);
    if (waitpid(run.child, &result.status, 0) != run.child) result.status = -1;
    for (size_t i = 0; i < REGION_WATCHED; i++) result.changed += run.region[i] != REGION_MARK;
    munmap(run.region, REGION_WATCHED + REGION_PAGE + REGION_STACK);
    return result;
}
