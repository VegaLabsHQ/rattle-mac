// Calls functions of the program on threads that this file starts.

#include "region.h"

#include <mach-o/dyld.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef int Compare(const void *, const void *);
typedef uint64_t Use(uint64_t);

static _Atomic uint64_t mistakes, drops, dropped_sum;

void note_drop(uint64_t sum) { drops++; dropped_sum += sum; }

_Bool were_dropped(uint64_t count, uint64_t sum) {
    _Bool result = drops == count && dropped_sum == sum;
    drops = dropped_sum = 0;
    return result;
}

// A release is optimized with this file, so an empty function would be seen through.
void touch(uint8_t *at) { __asm__ volatile("" : : "r"(at) : "memory"); }

// Runs this on so many threads at once, each of which gets a number from the first on. Gives how many mistakes there were.
static uint64_t run_threads(uint64_t count, void *body(void *), uint64_t first) {
    pthread_t threads[64];
    if (count > 64) abort();
    mistakes = 0;
    for (uint64_t i = 0; i < count; i++) if (pthread_create(&threads[i], NULL, body, (void *)(first + i))) abort();
    for (uint64_t i = 0; i < count; i++) if (pthread_join(threads[i], NULL)) abort();
    return mistakes;
}

static Compare *compare;
static Use *use;

#define SORTED 5000

static int compare_here(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

static void *sort_some(void *p) {
    uint64_t *all = malloc(SORTED * 8), *wanted = malloc(SORTED * 8), state = (uint64_t)p;
    for (int i = 0; i < SORTED; i++) wanted[i] = all[i] = state = state * 6364136223846793005 + 1442695040888963407;
    mistakes += use((uint64_t)p) != 1;
    qsort(all, SORTED, 8, compare);
    qsort(wanted, SORTED, 8, compare_here);
    mistakes += memcmp(all, wanted, SORTED * 8) != 0;
    mistakes += use((uint64_t)p) != 2;
    free(all);
    free(wanted);
    return NULL;
}

uint64_t sort_on_threads(Compare *own_compare, Use *own_use) {
    compare = own_compare;
    use = own_use;
    return run_threads(8, sort_some, 1);
}

static void *use_thrice(void *p) {
    for (uint64_t i = 1; i <= 3; i++) mistakes += use((uint64_t)p) != i;
    return NULL;
}

uint64_t use_on_threads(Use *own_use) {
    use = own_use;
    uint64_t all = 0;
    for (uint64_t i = 0; i < 20; i++) all += run_threads(50, use_thrice, i * 50);
    return all;
}

static pthread_key_t key;
static void use_late(void *p) { mistakes += use((uint64_t)p) != 1; }
static void *use_and_leave_late(void *p) {
    // The compiler of C++ uses this for a `thread_local` with a destructor. It runs after ours, and the one of the key later still.
    _tlv_atexit(use_late, p);
    mistakes += use(1) != 1;
    pthread_setspecific(key, p);
    mistakes += use(1) != 2;
    return NULL;
}

uint64_t use_as_threads_end(Use *own_use) {
    use = own_use;
    if (pthread_key_create(&key, use_late)) abort();
    return run_threads(1, use_and_leave_late, 100);
}

static void use_number(uint64_t number) { use(number); }

uint64_t overflow_stacks(Use *descend) {
    use = descend;
    uint64_t wrong = 0;
    struct overflow_run runs[8];
    for (uint64_t i = 0; i < 40; i++) {
        if (i % 8 == 0) for (uint64_t k = 0; k < 8; k++) runs[k] = start_overflow(use_number, i + k, i == 0);
        struct overflow it = end_overflow(runs[i % 8]);
        _Bool is_right = it.status != -1 && WIFSIGNALED(it.status) && WTERMSIG(it.status) == SIGTRAP && it.changed == 0 && !strcmp(it.said, "fatal: the stack overflowed\n");
        if (!is_right) fprintf(stderr, "the frame %llu: status %x, %zu bytes below the guard changed, said: %s\n", i, it.status, it.changed, it.said);
        wrong += !is_right;
    }
    return wrong;
}
