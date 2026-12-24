// Programs for `judge/mir/batch.c`. The good ones end, and each of the others takes too much of something.

#include <errno.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#define PROGRAM(name) unsigned char main_##name(void) __asm__("_" #name ".rattle_main"); \
    unsigned char main_##name(void)

static void print(uint64_t site, uint64_t value) {
    uint64_t record[2] = {site, value};
    if (write(1, record, sizeof record) != sizeof record) abort();
}

PROGRAM(returns) {
    print(1, 0x0a0a);
    print(2, 5);
    return 7;
}

// Nothing has written the memory that this reads, but for whoever had the stack before.
PROGRAM(reads) {
    volatile uint64_t words[512];
    print(1, words[100]);
    return 0;
}

PROGRAM(traps) {
    print(1, 1);
    __builtin_trap();
}

PROGRAM(illegal) {
    __asm__ volatile("udf #0");
    return 0;
}

PROGRAM(faults) {
    return *(volatile unsigned char *)8;
}

static uint64_t recurse(volatile uint64_t *above) {
    volatile uint64_t own[64];
    own[0] = above[0] + 1;
    return recurse(own) + own[0];
}

PROGRAM(overflows) {
    uint64_t first = 0;
    return (unsigned char)recurse(&first);
}

// More than each program may have. No page of it is ever used.
PROGRAM(maps) {
    void *pages = mmap(NULL, (size_t)2 << 30, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
    return pages == MAP_FAILED && errno == ENOMEM ? 1 : 0;
}

PROGRAM(prints) {
    static char zeros[1 << 20];
    for (;;)
        if (write(1, zeros, sizeof zeros) < 0) abort();
}

static void *wait_for_nothing(void *nothing) {
    (void)nothing;
    for (;;) pause();
}

// The runner ends this long before it has started all of them.
PROGRAM(starts) {
    for (int i = 0; i < 100; i++) {
        pthread_t thread;
        if (pthread_create(&thread, NULL, wait_for_nothing, NULL)) return 1;
    }
    return 0;
}

// Prints what it reads, until there is no more.
static unsigned char repeat(void) {
    char bytes[4];
    for (;;) {
        ssize_t count = read(0, bytes, sizeof bytes);
        if (count <= 0) return count < 0;
        if (write(1, bytes, (size_t)count) != count) abort();
    }
}

PROGRAM(repeats) { return repeat(); }
PROGRAM(waits) { return repeat(); }

#define ENDLESS(name) PROGRAM(name) { for (volatile int i = 0;; i++) {} }
ENDLESS(endless1)
ENDLESS(endless2)
ENDLESS(endless3)
ENDLESS(endless4)
ENDLESS(endless5)

PROGRAM(last) {
    return 0;
}
