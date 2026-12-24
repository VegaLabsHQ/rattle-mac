// Takes the place of the runtime in the programs that call tests. The number of a test decides what happens, and `call_test` gives
// what the official harness ends with. `HAS_IO` is defined in the program for the tests with `io` clauses.

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum { PASSED = 50, RETURNED_AN_ERROR = 51, NO_SUCH_TEST = 52 };

unsigned char rattle_main(void);

static const char *asked = "";

__attribute__((noreturn)) void rattle_abort(int kind) {
    (void)kind;
    abort();
}

static void write_more(size_t most) {
    static char block[1 << 16];
    memset(block, 'x', sizeof block);
    for (size_t written = 0; written < most; written += sizeof block) write(1, block, sizeof block);
}

static void take(size_t bytes) {
    char *block = malloc(bytes);
    for (size_t at = 0; at < bytes; at += 4096) ((volatile char *)block)[at] = 1;
}

// Starts a process that ends after some seconds, and says which it is. It has the outputs of this one.
static void leave(unsigned seconds) {
    int child = fork();
    if (child == 0) {
        sleep(seconds);
        _exit(0);
    }
    fprintf(stderr, "left %d\n", child);
}

unsigned char call_test(int has_io) {
    if (strcmp(asked, "none") == 0) return NO_SUCH_TEST;
    int number = atoi(asked);
    // The tests with `io` clauses have the numbers from 90 on.
    if ((number >= 90) != has_io) return NO_SUCH_TEST;
    struct sigaction handler;
    switch (number) {
    case 1:
        puts("nobody sees what a test writes that passes");
        return PASSED;
    case 2:
        fputs("Error: 3\n", stderr);
        return RETURNED_AN_ERROR;
    case 3:
        puts("on the way");
        fflush(stdout);
        fputs("panicked at src/lib.rs:3:5:\nthe number is 7\n", stderr);
        raise(SIGILL);
        break;
    case 4:
        fputs("fatal: the stack overflowed\n", stderr);
        raise(SIGTRAP);
        break;
    case 5: exit(0);
    case 6:
        leave(600);
        for (;;) pause();
    case 7: return getchar() == EOF ? PASSED : RETURNED_AN_ERROR;
    case 8: return getenv("VRC_TEST") ? RETURNED_AN_ERROR : PASSED;
    case 9:
        sigaction(SIGILL, NULL, &handler);
        return handler.sa_handler == SIG_DFL ? RETURNED_AN_ERROR : PASSED;
    case 10:
        take((size_t)96 << 20);
        return PASSED;
    case 11:
        write_more((size_t)8 << 20);
        for (;;) pause();
    case 12:
        leave(10);
        return PASSED;
    case 13:
        usleep(200000);
        return PASSED;
    case 90: return PASSED;
    }
    abort();
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    asked = argv[1];
    return rattle_main();
}
