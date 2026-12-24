#include <stdint.h>

// A full barrier for the harness of the memory order tests. Their controls are built without the order of any atomic operation, and
// that includes those which the harness itself uses to start and end a round.

void judge_barrier(void) { __asm__ volatile("dmb ish" ::: "memory"); }

// The clock that all cores share. It orders no access to memory, so a thread may still be ahead of it.
uint64_t judge_ticks(void) {
    uint64_t ticks;
    __asm__ volatile("mrs %0, cntvct_el0" : "=r"(ticks));
    return ticks;
}
