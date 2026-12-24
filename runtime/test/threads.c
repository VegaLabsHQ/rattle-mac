// Tests of threads, and of sleeping and waking.

#include "test.h"

#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

static uint64_t now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }

// ---- Threads

static _Atomic uint32_t done;
static size_t stack_size;
static int64_t thread_number;
static void look_around(void *p) {
    IS(*(int *)p, 7);
    IS(pthread_main_np(), 0);
    stack_size = pthread_get_stacksize_np(pthread_self());
    thread_number = rattle_sys_gettid();
    done = 1;
    rattle_wake((uint32_t *)&done, 1);
}
static void spawn_and_wait(uint64_t size) {
    int value = 7;
    done = 0;
    IS(rattle_spawn(look_around, &value, size), 1);
    while (!done) rattle_wait((uint32_t *)&done, 0, 0, 0);
}

// Starts a thread that asks for this much, and sees whether its stack has this size and the runtime's own part, in whole pages, but
// not much more. macOS adds some KiB, and so do the sanitizers.
static void check_stack(uint64_t asked, uint64_t size) {
    spawn_and_wait(asked);
    uint64_t whole = (size + sizeof(struct fault_stack) + HOST_PAGE - 1) & ~(HOST_PAGE - 1);
    HOLDS(stack_size >= whole && stack_size < whole + (64 << 10));
}

TEST(spawning) {
    check_stack(1, 100 << 10);
    HOLDS(thread_number > 0 && thread_number != rattle_sys_getpid());
    // A program that asks for little mustn't be given much more, or it hides that it needs more.
    check_stack(512 << 10, 512 << 10);
    check_stack(8 << 20, 8 << 20);
    // One that names no size gets what `ulimit -s` says. A program with a stack of the linker's can't change that itself, so the
    // official tests `in_thread_overflows` and `in_thread_finishes` try other limits (`judge/suite`).
    struct rlimit limit;
    IS(getrlimit(RLIMIT_STACK, &limit), 0);
    check_stack(0, limit.rlim_cur);
    // macOS has no room for these, and the last two would wrap.
    IS(rattle_spawn(look_around, NULL, (uint64_t)1 << 47), 0);
    IS(rattle_spawn(look_around, NULL, UINT64_MAX), 0);
    IS(rattle_spawn(look_around, NULL, UINT64_MAX - 0x3fff), 0);
}

static _Atomic uint32_t running;
static _Atomic uint64_t started;
static void count_one(void *p) {
    (void)p;
    started++;
    if (atomic_fetch_sub(&running, 1) == 1) rattle_wake((uint32_t *)&running, 1);
}
static void start_many(int batches) {
    for (int i = 0; i < batches; i++) {
        running = 50;
        for (int k = 0; k < 50; k++) IS(rattle_spawn(count_one, NULL, 0), 1);
        for (uint32_t left; (left = running);) rattle_wait((uint32_t *)&running, left, 0, 0);
    }
}
TEST(million_threads) {
    start_many(1000);
    struct memory before = measure_memory();
    start_many(20000);
    struct memory after = measure_memory();
    IS(started, 1050000);
    fprintf(stderr, "a million threads: used %+lld bytes, mapped %+lld bytes\n", after.used - before.used, after.mapped - before.mapped);
    // The least that `malloc` gives is 16 bytes, so one leak in each start would be 16 MB. The sanitizers keep notes on threads.
    if (!IS_SANITIZED) HOLDS((int64_t)(after.used - before.used) < 4 << 20 && (int64_t)(after.mapped - before.mapped) < 512 << 20);
}

// ---- Sleeping and waking

TEST(waiting) {
    uint32_t word = 5;
    // These return at once: the word has changed, or there is no time.
    rattle_wait(&word, 4, 0, 0);
    rattle_wait(&word, 5, 1, 0);
    uint64_t start = now(), slept = 0;
    // A wait may end early, but not each time.
    for (int i = 0; i < 20; i++) rattle_wait(&word, 5, 1, 10000000);
    slept = now() - start;
    HOLDS(slept > 100000000 && slept < 20000000000);
    // Nobody is waiting.
    rattle_wake(&word, 1);
    rattle_wake(&word, UINT32_MAX);
}

// The longest time that a program can give isn't an error, which would make a loop like this one spin.
static _Atomic uint32_t flag;
static void wait_long(int index) {
    if (index == 1) { usleep(200000); flag = 1; rattle_wake((uint32_t *)&flag, 1); return; }
    int waits = 0;
    for (; !flag; waits++) rattle_wait((uint32_t *)&flag, 0, 1, UINT64_MAX);
    HOLDS(waits < 20);
}
TEST(long_wait) { run_threads(2, wait_long); }

// Pairs of threads take turns. Each turn is one wake, and one wait that ends by it. A lost wake stops its pair for good.
#define PAIRS 4
#define TURNS 1250000
static struct { _Alignas(128) _Atomic uint32_t turn; uint32_t mine[2]; } tables[PAIRS];
static _Atomic int is_finished;
static void take_turns(int index) {
    if (index == PAIRS * 2) {
        // Tells a lost wake from a slow computer.
        for (uint64_t last = UINT64_MAX;;) {
            for (int i = 0; i < 300; i++) { if (is_finished == PAIRS * 2) return; usleep(100000); }
            uint64_t total = 0;
            for (int i = 0; i < PAIRS; i++) total += atomic_load(&tables[i].turn);
            if (total == last && is_finished != PAIRS * 2) fail(__FILE__, __LINE__, "the turns of all pairs stopped, so a wake was lost after", (int64_t)total, 2 * PAIRS * (int64_t)TURNS);
            last = total;
        }
    }
    _Atomic uint32_t *turn = &tables[index / 2].turn;
    for (uint32_t next = index % 2; next < 2 * TURNS; next += 2) {
        for (uint32_t seen; (seen = atomic_load_explicit(turn, memory_order_acquire)) != next;) rattle_wait((uint32_t *)turn, seen, 0, 0);
        tables[index / 2].mine[index % 2]++;
        atomic_store_explicit(turn, next + 1, memory_order_release);
        rattle_wake((uint32_t *)turn, 1);
    }
    is_finished++;
}
TEST(ten_million_wakes) {
    run_threads(PAIRS * 2 + 1, take_turns);
    uint64_t total = 0;
    for (int i = 0; i < PAIRS; i++) total += tables[i].mine[0] + tables[i].mine[1];
    IS(total, 10000000);
}

static _Atomic uint32_t gate, asleep, awake;
static void sleep_at_gate(int index) {
    if (index == 6) {
        while (asleep < 6) usleep(1000);
        usleep(200000);
        // The word stays the same, so only a wake ends a wait here.
        rattle_wake((uint32_t *)&gate, 2);
        usleep(200000);
        HOLDS(awake >= 2);
        // More than there are, so all of them.
        rattle_wake((uint32_t *)&gate, 9);
        return;
    }
    asleep++;
    rattle_wait((uint32_t *)&gate, 0, 0, 0);
    awake++;
}
TEST(waking_some) { run_threads(7, sleep_at_gate); IS(awake, 6); }
