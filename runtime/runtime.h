// What a compiled program needs from macOS, and what the files of this folder share.
//
//   start.c    the process's `main`, and the program's arguments
//   enter.c    calls from C
//   threads.c  ending in an abort, stacks that overflow, threads, sleeping and waking
//   pages.c    mapping and unmapping memory
//   calls.c    Linux's system calls
//
// The code that `translate` makes calls the functions that are declared here, and those of `calls.c`. Only `start.c`
// needs a program with a `main`.

#pragma once

#include <signal.h>
#include <stddef.h>
#include <stdint.h>

// macOS's own pages on arm64. MIR's have 4 KiB, as on x86-64.
#define HOST_PAGE ((uint64_t)16384)

// No address of a program is this large, on x86-64 or here. A size that is below this can be rounded up safely.
#define ADDRESS_SPACE ((uint64_t)1 << 47)

// The program's `main`, which `translate` makes. Its result is the exit code.
extern unsigned char rattle_main(void);

// Pointers to the first argument, the first variable and the end of their strings. Then the same three for
// the lists of their addresses. Each list ends with a null. All are empty in a library.
extern uintptr_t rattle_input_bounds[6];

// MIR's kinds of abort.
enum { PANICKED, STACK_OVERFLOWED, HEAP_OVERFLOWED, TYPE_TOO_LARGE, TOO_MANY_TABLES };
__attribute__((noreturn, cold)) void rattle_abort(int kind);

// Has every thread's overflow end the process as an abort, once `watch_stack` has run on that thread.
void rattle_catch_overflows(void);
int rattle_is_catching_overflows(void);

// The stack that a fault's handler runs on. It is a local of the thread's first function: an overflow is at the other end.
struct fault_stack { _Alignas(16) char bytes[131072]; };
void rattle_watch_stack(struct fault_stack *own);
// Gives this thread another stack for handlers, or none, and tells whether that worked. It can't while one of them runs there.
int rattle_replace_stack(stack_t other);
// Lets the handler run on a thread that has another stack for it.
void rattle_unblock_faults(void);

// What `translate` makes of a program that C calls.
struct rattle_program {
    // Drops the thread locals that this thread has used. Null if the program has none that could need it.
    void (*drop_locals)(void);
    // Makes each thread local what it is in a new thread.
    void (*clear_locals)(void);
    // It has no `main`, which is C's.
    unsigned char is_library;
};

// Each call from C starts with this. It gives the count of such calls on this thread that haven't returned, and the call
// takes itself from that as it returns.
uint64_t *rattle_enter(const struct rattle_program *program);

// The runtime calls these around the program's own code on a thread that it has started, and before `rattle_main`. Such a
// thread is ready for calls from C, and drops its thread locals itself.
void rattle_begin_main(void);
void rattle_begin_thread(void);
void rattle_end_thread(void);

// Starts a thread, and gives 0 if macOS refuses. The size is for the program's own calls, and 0 means what `ulimit -s` says.
unsigned char rattle_spawn(void (*entry)(void *), void *argument, uint64_t size);

// Sleeps while the word holds what is expected. It may return early.
void rattle_wait(uint32_t *word, uint32_t expected, int has_timeout, uint64_t nanoseconds);
void rattle_wake(uint32_t *word, uint32_t count);

// Memory that starts as zeros, or null.
void *rattle_map_pages(uint64_t size);
// The start is a multiple of 4 KiB. So is the size, unless this is the end of the mapping.
void rattle_unmap_pages(void *start, uint64_t size);
void *rattle_remap_pages(void *start, uint64_t size, uint64_t new_size);
