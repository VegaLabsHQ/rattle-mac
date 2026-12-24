// Starts the programs of the tests, in place of the runtime. It prints the arguments, and ends in a signal if one asks for that.

#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

unsigned char rattle_main(void);

__attribute__((noreturn)) void rattle_abort(int kind) {
    (void)kind;
    abort();
}

// This takes the place of the system's, which is in the list of functions that take any number of arguments. It gives the first one
// that has no name.
int fcntl(int file, int command, ...) {
    va_list rest;
    va_start(rest, command);
    int value = va_arg(rest, int);
    va_end(rest);
    return file == 5 && command == 6 ? value : 0;
}

static void end(int number) {
    (void)number;
    _exit(99);
}

int main(int argc, char **argv) {
    // The code 99 is for a stack that has overflowed. The handler needs another one.
    static char stack[1 << 16];
    sigaltstack(&(stack_t){.ss_sp = stack, .ss_size = sizeof stack}, NULL);
    struct sigaction overflow = {.sa_handler = end, .sa_flags = SA_ONSTACK};
    sigaction(SIGSEGV, &overflow, NULL);
    sigaction(SIGBUS, &overflow, NULL);
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "signal")) raise(SIGILL);
        puts(argv[i]);
    }
    return rattle_main();
}
