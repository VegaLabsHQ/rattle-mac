// What the process of a test does before its `main`, if `vrc test` has started it. That says so with a variable: how many seconds
// the test may take, and `signals` if a panic is to end it with its signal.

#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static const char variable[] = "VRC_TEST";

// As a shell tells of a program that a signal has ended. macOS writes no crash report then, which would take longer than the test.
static void end(int number) { _exit(128 + number); }

__attribute__((constructor)) static void prepare(void) {
    const char *value = getenv(variable);
    if (!value) return;
    char *rest;
    unsigned long seconds = strtoul(value, &rest, 10);
    // `vrc` ends the test before this does, unless something has ended `vrc`.
    alarm((unsigned)seconds + 5);
    if (strcmp(rest, " signals")) {
        signal(SIGILL, end);
        signal(SIGTRAP, end);
    }
    // The test sees the same variables as any other program.
    unsetenv(variable);
}
