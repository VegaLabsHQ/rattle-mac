// Loaded into a program that is going to crash, with DYLD_INSERT_LIBRARIES. In place of a crash report, it writes a line
// to the standard error for each frame that is in the program itself, from the innermost out: `frame` and how far its
// instruction is from the start of the program's file in memory. For the frames that called others, that is the call.

#include <crt_externs.h>
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/ucontext.h>
#include <unistd.h>

#define MOST_FRAMES 64
#define INSTRUCTION 4

static void write_frame(uintptr_t at) {
    Dl_info found;
    const void *own = _NSGetMachExecuteHeader();
    if (!dladdr((void *)at, &found) || found.dli_fbase != own) return;
    dprintf(2, "frame 0x%lx\n", at - (uintptr_t)own);
}

static void on_crash(int number, siginfo_t *info, void *context) {
    (void)info;
    const ucontext_t *user = context;
    write_frame(user->uc_mcontext->__ss.__pc);
    // Each frame starts with the address of the one that called it, and then where that goes on.
    const uintptr_t *frame = (const uintptr_t *)user->uc_mcontext->__ss.__fp;
    for (int count = 0; frame && count < MOST_FRAMES; count++) {
        write_frame(frame[1] - INSTRUCTION);
        const uintptr_t *next = (const uintptr_t *)frame[0];
        if (next <= frame) break;
        frame = next;
    }
    _exit(128 + number);
}

__attribute__((constructor)) static void catch_crashes(void) {
    struct sigaction action = {.sa_sigaction = on_crash, .sa_flags = SA_SIGINFO};
    sigaction(SIGILL, &action, NULL);
    sigaction(SIGTRAP, &action, NULL);
}
