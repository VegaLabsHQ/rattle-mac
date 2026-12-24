// Starts programs for the tests, in place of the runtime.
//
// Each argument is a case, by its number. The program learns the number from `chosen`, and tells its results to
// `report`. A case runs in a process of its own, and gives a line: what it reported, and how it ended. An `x` and
// a count after the number runs the case on that many threads at once. `stack` runs it near the end of a stack,
// and `unprobed` does that with another program, whose functions don't touch each page of their frames.

#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

unsigned char rattle_main(void);
unsigned char unprobed_main(void);

// The kinds of abort end with exit codes of their own here, for a test to tell them apart.
#define ABORTED 200

static uint64_t case_number;

__attribute__((noreturn)) void rattle_abort(int kind) {
    _exit(ABORTED + kind);
}

uint64_t chosen(void) {
    return case_number;
}

static _Thread_local uint64_t open_calls;

// The runtime makes the thread ready here.
uint64_t *rattle_enter(const void *program) {
    (void)program;
    open_calls++;
    return &open_calls;
}

void report(uint64_t value) {
    char line[32];
    int n = snprintf(line, sizeof line, " %llu", value);
    write(1, line, (size_t)n);
}

// Nanoseconds since some moment.
uint64_t now(void) {
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
}

uint64_t first_byte(const uint8_t *bytes) {
    return bytes[0];
}

// Checks how small numbers and a slice arrive.
uint64_t received(_Bool yes, uint8_t a, int8_t b, uint16_t c, int16_t d, const uint8_t *bytes, uint64_t count) {
    uint64_t sum = 0;
    for (uint64_t i = 0; i < count; i++) sum += bytes[i];
    return yes == 1 && a == 250 && b == -3 && c == 65000 && d == -300 ? sum : 0;
}

// ---- Structs, which C has rules of its own for

struct Large { uint64_t words[5]; };
struct Pair { uint64_t first, second; };
struct Bytes { uint8_t bytes[12]; };

// It changes what it is given, as C may.
uint64_t large(struct Large large) {
    volatile uint64_t *words = large.words;
    words[0] += 1000;
    return words[0] + words[4];
}

uint64_t pair(struct Pair pair) {
    return pair.first * 10 + pair.second;
}

// The registers are all taken before the pair.
uint64_t crowded(uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e, uint64_t f, uint64_t g,
                             uint64_t h, struct Pair pair, int8_t last) {
    return a + b + c + d + e + f + g + h == 36 && last == -7 ? pair.first * 10 + pair.second : 0;
}

// One register is left, but these bytes need two. Then nothing after them gets that one either.
uint64_t split(uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e, uint64_t f, uint64_t g,
                           struct Bytes bytes, uint64_t last) {
    return a + b + c + d + e + f + g == 28 ? bytes.bytes[0] * 100 + bytes.bytes[11] * 10 + last : 0;
}

// A slice is two arguments, so the last register has its address and the stack its length.
uint64_t straddled(uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e, uint64_t f, uint64_t g,
                               const uint8_t *bytes, uint64_t count, const uint8_t *more, uint64_t more_count,
                               uint8_t *changed, uint64_t changed_count, _Bool last) {
    if (a + b + c + d + e + f + g != 28 || !last) return 0;
    return bytes[0] * 100000 + count * 10000 + more[0] * 100 + more_count * 10 + (changed == bytes) + changed_count;
}

enum Sign { Negative = -3, Positive = 3 };

// The caller has widened it to 32 bits.
uint64_t sign(int8_t sign) {
    return sign == Negative ? 1 : sign == Positive ? 2 : 0;
}

// ---- Functions of the program that C calls

typedef struct Bytes Entered(_Bool, int8_t, const uint8_t *, uint64_t, struct Pair, struct Large, const uint8_t *, uint64_t);

// An empty slice may have no address in C.
uint64_t enter(Entered *entered) {
    static const uint8_t bytes[] = {5, 6, 9};
    struct Bytes got = entered(1, -3, NULL, 0, (struct Pair){7, 8}, (struct Large){{1, 2, 3, 4, 5}}, bytes, sizeof bytes);
    return open_calls ? 0 : got.bytes[0] * 100 + got.bytes[11];
}

// Gives small numbers random bits above their own, which no C compiler does. The result has to be widened all the same.
uint64_t enter_with_more_bits(uint32_t (*entered)(uint32_t, uint32_t, uint32_t)) {
    return entered(0xffffff00, 0xabcdeffe, 0x12345678) == 0xfffffffe && entered(0x54321001, 0xabcdeffe, 0x12345678) == 0x78;
}

static void check(int is_right, const char *what) {
    if (is_right) return;
    perror(what);
    exit(1);
}

// ---- Threads

static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t all_ran = PTHREAD_COND_INITIALIZER;
static int waiting;

// Each stays until all have run, so that no two have the same memory.
static void *run_on_thread(void *result) {
    *(int *)result = rattle_main();
    pthread_mutex_lock(&mutex);
    if (--waiting == 0) pthread_cond_broadcast(&all_ran);
    while (waiting > 0) pthread_cond_wait(&all_ran, &mutex);
    pthread_mutex_unlock(&mutex);
    return NULL;
}

static int run_on_threads(int count) {
    pthread_t threads[256];
    int results[256], result = 0;
    check(count <= 256, "too many threads");
    waiting = count;
    for (int i = 0; i < count; i++) check(!pthread_create(&threads[i], NULL, run_on_thread, &results[i]), "pthread_create");
    for (int i = 0; i < count; i++) {
        pthread_join(threads[i], NULL);
        if (results[i]) result = results[i];
    }
    return result;
}

// ---- The end of a stack

// From the lowest address: pages that nothing may touch, the guard, and the stack.
#define PAGE ((size_t)16384)
#define WATCHED (PAGE * 16)
#define STACK ((size_t)1 << 20)
#define LEFT ((size_t)20000)
#define MARK 0xa5

static uint8_t *region;
static unsigned char (*near_end)(void);

// As the runtime does, this ends with SIGTRAP where the guard was touched.
static void on_fault(int number, siginfo_t *info, void *context) {
    (void)number, (void)context;
    uint8_t *at = info->si_addr;
    if (at >= region + WATCHED && at < region + WATCHED + PAGE) __asm__ volatile("brk #1");
    _exit(3);
}

__attribute__((noinline)) static int use_stack(void) {
    uint8_t here;
    size_t left = (size_t)(&here - (region + WATCHED + PAGE));
    volatile uint8_t *space = __builtin_alloca(left - LEFT);
    space[0] = 1;
    int result = near_end();
    return result + space[0] - 1;
}

static void *run_near_end(void *result) {
    static char own[65536];
    stack_t alternate = {.ss_sp = own, .ss_size = sizeof own};
    sigaltstack(&alternate, NULL);
    *(int *)result = use_stack();
    return NULL;
}

static int run_on_small_stack(void) {
    struct sigaction action = {.sa_sigaction = on_fault, .sa_flags = SA_SIGINFO | SA_ONSTACK};
    sigaction(SIGSEGV, &action, NULL);
    sigaction(SIGBUS, &action, NULL);
    pthread_attr_t attributes;
    pthread_t thread;
    int result = 1;
    pthread_attr_init(&attributes);
    check(!pthread_attr_setstack(&attributes, region + WATCHED + PAGE, STACK), "pthread_attr_setstack");
    check(!pthread_create(&thread, &attributes, run_near_end, &result), "pthread_create");
    pthread_join(thread, NULL);
    return result;
}

static void make_region(void) {
    region = mmap(NULL, WATCHED + PAGE + STACK, PROT_READ | PROT_WRITE, MAP_ANON | MAP_SHARED, -1, 0);
    check(region != MAP_FAILED, "mmap");
    memset(region, MARK, WATCHED);
    check(!mprotect(region + WATCHED, PAGE, PROT_NONE), "mprotect");
}

// How many of the watched bytes changed.
static size_t changed(void) {
    size_t count = 0;
    for (size_t i = 0; i < WATCHED; i++) count += region[i] != MARK;
    return count;
}

int main(int argc, char **argv) {
    for (int i = 1; i < argc; i++) {
        char *rest;
        case_number = strtoull(argv[i], &rest, 10);
        int is_on_small_stack = !strcmp(rest, "stack") || !strcmp(rest, "unprobed");
        near_end = !strcmp(rest, "unprobed") ? unprobed_main : rattle_main;
        if (is_on_small_stack) make_region();
        pid_t child = fork();
        check(child >= 0, "fork");
        if (!child) {
            // A case that never ends is one that went wrong.
            alarm(60);
            if (is_on_small_stack) _exit(run_on_small_stack());
            _exit(*rest == 'x' ? run_on_threads(atoi(rest + 1)) : rattle_main());
        }
        int status;
        check(waitpid(child, &status, 0) == child, "waitpid");
        if (is_on_small_stack) printf(" %zu", changed());
        if (WIFSIGNALED(status)) printf(" signal %d\n", WTERMSIG(status));
        else printf(" exit %d\n", WEXITSTATUS(status));
        fflush(stdout);
    }
}
