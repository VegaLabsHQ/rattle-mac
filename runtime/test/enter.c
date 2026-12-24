// Tests of calls from C, mostly on threads that C has started. A struct is in place of a program's thread locals here, and `malloc`
// in place of its heap. `judge/enter` has the same for real programs.

#include "test.h"
#include "region.h"

#include <mach-o/dyld.h>
#include <signal.h>
#include <stdatomic.h>

// ---- What a program would have

// As in a program, zeros are what each thread starts with, and one that was dropped can't be used again.
static _Thread_local struct { int count, is_dropped; uint64_t *list; } local;
static _Atomic uint64_t ends, drops, dropped_sum, clears;

// Drops may call C, which may call the program again.
static void (*_Atomic while_dropping)(void);

static void drop_locals(void) {
    ends++;
    if (!local.list) return;
    drops++;
    for (int i = 0; i < local.count; i++) dropped_sum += local.list[i];
    free(local.list);
    local.list = NULL;
    local.is_dropped = 1;
    void (*then)(void) = while_dropping;
    if (then) then();
}
static void clear_locals(void) { clears++; memset(&local, 0, sizeof local); }
static const struct rattle_program program = {drop_locals, clear_locals, 0};

// A function that C calls, as `translate` writes it: this is between the two calls of the runtime.
static uint64_t add(uint64_t value) {
    uint64_t *open = rattle_enter(&program);
    HOLDS(!local.is_dropped);
    HOLDS(*open >= 1);
    uint64_t *longer = malloc((size_t)(local.count + 1) * 8);
    if (local.list) memcpy(longer, local.list, (size_t)local.count * 8);
    free(local.list);
    local.list = longer;
    local.list[local.count++] = value;
    uint64_t count = (uint64_t)local.count;
    --*open;
    return count;
}

static void run_foreign(int count, void *(*body)(void *), uint64_t first) {
    pthread_t threads[64];
    HOLDS(count <= 64);
    for (int i = 0; i < count; i++) IS(pthread_create(&threads[i], NULL, body, (void *)(first + (uint64_t)i)), 0);
    for (int i = 0; i < count; i++) IS(pthread_join(threads[i], NULL), 0);
}

// ---- Many threads

#define SORTED 20000
static _Atomic uint64_t comparisons;

// It allocates, so that threads that C has started use the heap side by side.
static int compare(const void *a, const void *b) {
    uint64_t *open = rattle_enter(&program);
    uint64_t *copy = malloc(16);
    memcpy(copy, a, 8);
    memcpy(copy + 1, b, 8);
    int result = (copy[0] > copy[1]) - (copy[0] < copy[1]);
    free(copy);
    comparisons++;
    --*open;
    return result;
}
static void *sort_some(void *p) {
    uint64_t *all = malloc(SORTED * 8), state = (uint64_t)p, sum = 0, sorted_sum = 0;
    for (int i = 0; i < SORTED; i++) sum += all[i] = state = state * 6364136223846793005 + 1442695040888963407;
    add((uint64_t)p);
    qsort(all, SORTED, 8, compare);
    IS(add((uint64_t)p), 2);
    for (int i = 0; i < SORTED; i++) { sorted_sum += all[i]; HOLDS(i == 0 || all[i - 1] <= all[i]); }
    IS(sorted_sum, sum);
    free(all);
    return NULL;
}
static void *add_thrice(void *p) {
    for (uint64_t i = 1; i <= 3; i++) IS(add((uint64_t)p), i);
    return NULL;
}
TEST(enter) {
    run_foreign(8, sort_some, 1);
    HOLDS(comparisons > 8 * SORTED);
    IS(ends, 8);
    IS(drops, 8);
    IS(dropped_sum, 2 * 36);
    ends = drops = dropped_sum = 0;
    run_foreign(50, add_thrice, 0);
    struct memory before = measure_memory();
    for (uint64_t i = 1; i < 20; i++) run_foreign(50, add_thrice, i * 50);
    struct memory after = measure_memory();
    // Each thread had its own, and dropped it once.
    IS(ends, 1000);
    IS(drops, 1000);
    IS(dropped_sum, 3 * 999 * 1000 / 2);
    IS(clears, 0);
    // Each of the last 950 threads would leave a stack for the handler of a fault.
    if (!IS_SANITIZED) HOLDS((int64_t)(after.mapped - before.mapped) < 950 * (int64_t)sizeof(struct fault_stack) / 4);
}

// ---- How threads end

static pthread_key_t key;
static void add_late(void *p) { IS(add((uint64_t)p), 1); }
static void *add_and_leave_late(void *p) {
    // C's destructors for C++ run in the reverse of this order, and the one of the key after all of them.
    _tlv_atexit(add_late, p);
    IS(add(1), 1);
    pthread_setspecific(key, p);
    IS(add(1), 2);
    return NULL;
}
static _Atomic int visits;
static void visit(void) {
    uint64_t *open = rattle_enter(&program);
    IS(*open, 1);
    visits++;
    --*open;
}
static void *add_once(void *p) { IS(add((uint64_t)p), 1); return NULL; }
static void rattle_thread(void *p) {
    IS(add(1), 1);
    // The library does this at the end of its own threads.
    drop_locals();
    _tlv_atexit(add_late, p);
    pthread_setspecific(key, p);
}
static void wait_for(_Atomic uint64_t *count, uint64_t wanted) {
    for (int i = 0; i < 10000 && *count != wanted; i++) usleep(1000);
    IS(*count, wanted);
}
TEST(enter_ends) {
    IS(pthread_key_create(&key, add_late), 0);
    // The thread locals were dropped by the time of the late calls, which get new ones. Those are dropped too.
    run_foreign(1, add_and_leave_late, 100);
    IS(ends, 3);
    IS(drops, 3);
    IS(dropped_sum, 2 + 100 + 100);
    IS(clears, 1);

    // A call that comes while the thread locals are dropped has the same ones, and gives the thread no second end.
    drops = dropped_sum = clears = 0;
    while_dropping = visit;
    run_foreign(1, add_once, 7);
    while_dropping = NULL;
    IS(visits, 1);
    IS(clears, 0);
    IS(drops, 1);

    // The runtime's own threads drop what they have themselves. Only what comes after that is dropped here.
    ends = drops = dropped_sum = clears = 0;
    IS(rattle_spawn(rattle_thread, (void *)5, 0), 1);
    wait_for(&drops, 3);
    IS(dropped_sum, 1 + 5 + 5);
    IS(ends, 3);

    // The first thread is ready from the start, and ends with the process.
    drops = 0;
    IS(add(1), 1);
    IS(add(1), 2);
    IS(drops, 0);
}

// `exit` runs the destructors of its own thread, while others go on. A call from C is still open on it here.
static void at_exit(void) { _exit(drops == 0 ? 17 : 1); }
static void *exit_in_call(void *p) {
    add((uint64_t)p);
    uint64_t *open = rattle_enter(&program);
    IS(*open, 1);
    exit(1);
}
TEST(enter_exit) {
    atexit(at_exit);
    run_foreign(1, exit_in_call, 1);
}

// ---- The stack for the handler of a fault

static stack_t current_stack(void) {
    stack_t now;
    IS(sigaltstack(NULL, &now), 0);
    return now;
}
static _Alignas(16) char own_stack[65536];
static void own_is_left(void) { HOLDS(current_stack().ss_sp == own_stack); }
// AddressSanitizer has given the thread a stack too, and takes away whichever is there when the thread ends.
static stack_t earlier_stack;
static void put_back(void *p) { (void)p; own_is_left(); HOLDS(rattle_replace_stack(earlier_stack)); }
static void *enter_with_own_stack(void *p) {
    earlier_stack = current_stack();
    IS(sigaltstack(&(stack_t){.ss_sp = own_stack, .ss_size = sizeof own_stack}, NULL), 0);
    // This runs after the program's part of the thread has ended.
    _tlv_atexit(put_back, NULL);
    add((uint64_t)p);
    own_is_left();
    return NULL;
}
static void has_stack(void *p) {
    (void)p;
    uint64_t *open = rattle_enter(&program);
    stack_t now = current_stack();
    IS(now.ss_flags, 0);
    // The thread's own stack is in use while it ends, so the handler can't have a part of that.
    char *top = pthread_get_stackaddr_np(pthread_self()), *end = top - pthread_get_stacksize_np(pthread_self());
    HOLDS((char *)now.ss_sp >= top || (char *)now.ss_sp + now.ss_size <= end);
    // It would fault here if it were gone.
    *(volatile char *)now.ss_sp = 1;
    ((volatile char *)now.ss_sp)[now.ss_size - 1] = 1;
    --*open;
}
static void *enter_again_late(void *p) {
    _tlv_atexit(has_stack, NULL);
    has_stack(p);
    return NULL;
}
static _Atomic uint64_t late_calls;
static void count_late(void *p) { has_stack(p); late_calls++; }
static void leave_late(void *p) { _tlv_atexit(count_late, p); }
TEST(enter_fault_stacks) {
    run_foreign(1, enter_with_own_stack, 1);
    run_foreign(1, enter_again_late, 1);
    // One of the runtime's own threads has a part of its stack for this, but only until its function returns.
    IS(rattle_spawn(leave_late, NULL, 0), 1);
    wait_for(&late_calls, 1);
}

static void exit_from_handler(int number) { (void)number; exit(18); }
static void *exit_on_fault_stack(void *p) {
    add((uint64_t)p);
    raise(SIGUSR1);
    return NULL;
}
TEST(enter_exit_on_stack) {
    struct sigaction action = {.sa_handler = exit_from_handler, .sa_flags = SA_ONSTACK};
    IS(sigaction(SIGUSR1, &action, NULL), 0);
    run_foreign(1, exit_on_fault_stack, 1);
}

// ---- A call that comes too early

__attribute__((constructor)) static void before_main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "enter_early")) add(1);
}
TEST(enter_early) {}

// ---- Stacks that overflow

// Frames on both sides of a page's size, which is that of the guard, and of its multiples.
#define FRAMES(X) \
    X(16) X(32) X(64) X(128) X(256) X(512) X(1024) X(1536) X(2048) X(3072) \
    X(4000) X(4096) X(4200) X(6144) X(8000) X(8192) X(8400) X(10240) X(12288) X(14336) \
    X(16000) X(16256) X(16384) X(16512) X(16640) X(20480) X(24576) X(32000) X(32768) X(33000) \
    X(40960) X(49152) X(65000) X(65536) X(66000) X(98304) X(131072) X(163840) X(196608) X(262144)

// Only its lowest byte is written before the next call, so nothing but the compiler's own checks touches the rest.
static volatile int is_endless = 1;
#define DESCEND(size) \
    __attribute__((noinline)) static uint64_t descend_##size(uint64_t depth) { \
        volatile char frame[size]; \
        frame[0] = (char)depth; \
        return is_endless ? descend_##size(depth + 1) + (uint64_t)frame[0] : 0; \
    }
FRAMES(DESCEND)
static uint64_t (*const descents[])(uint64_t) = {
#define NAME(size) descend_##size,
    FRAMES(NAME)
};
static void descend(uint64_t which) {
    uint64_t *open = rattle_enter(&program);
    descents[which](0);
    --*open;
}
static void is_overflow(struct overflow it) {
    HOLDS(it.status != -1 && WIFSIGNALED(it.status));
    IS(WTERMSIG(it.status), SIGTRAP);
    IS(strcmp(it.said, "fatal: the stack overflowed\n"), 0);
    IS(it.changed, 0);
}
TEST(enter_stack) {
    IS(sizeof descents / sizeof *descents, 40);
    // A few at once, since a process with a sanitizer takes long to copy.
    struct overflow_run runs[8];
    for (uint64_t i = 0; i < 40; i++) {
        if (i % 8 == 0) for (uint64_t k = 0; k < 8; k++) runs[k] = start_overflow(descend, i + k, 0);
        is_overflow(end_overflow(runs[i % 8]));
    }
}

// A fault whose signal is blocked would never end the process: the instruction runs again and again.
static void descend_here(void *p) { descents[(uint64_t)p](0); }
static void descend_on_thread_of_ours(uint64_t which) {
    uint64_t *open = rattle_enter(&program);
    IS(rattle_spawn(descend_here, (void *)which, 1 << 20), 1);
    --*open;
    for (;;) pause();
}
TEST(enter_blocked_stack) {
    struct overflow_run here = start_overflow(descend, 7, 1), ours = start_overflow(descend_on_thread_of_ours, 7, 1);
    is_overflow(end_overflow(here));
    is_overflow(end_overflow(ours));
}
