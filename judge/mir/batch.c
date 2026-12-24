// Runs many programs that are all in this executable, since macOS takes seconds to look at each new one.
//
// usage: batch RESULTS SECONDS INPUTS
//
// `translate programs` made the programs. `programs.inc` has a line `PROGRAM(NAME)` for each. Every program runs in a
// process of its own, and twice: its stack holds zeros before the first run, and 0xa5 before the second. So one that
// reads memory which it hasn't written gives two results. If the folder INPUTS has a file `NAME.input`, the program reads
// that from its standard input, and else nothing.
//
// For each run RESULTS gets a line, and then what the program wrote to its standard output. The line has the program's
// name, the byte in its stack, how it ended and how many bytes it wrote. How it ended is its exit status as a shell gives
// it, or what it had too much of: `time`, `output` or `threads`. After too many programs that ran out of time, the others
// are `skipped`.
//
// A program that was compiled wrongly may do anything that a program can. So each has limits, and none may bring this
// computer near its own: a process that starts threads without end makes macOS panic.

#include "../../runtime/runtime.h"

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <mach/mach.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

#define PROGRAM(name) unsigned char main_##name(void) __asm__("_" #name ".rattle_main");
#include "programs.inc"
#undef PROGRAM

struct program { const char *name; unsigned char (*main)(void); };

static const struct program programs[] = {
#define PROGRAM(name) {#name, main_##name},
#include "programs.inc"
#undef PROGRAM
};

#define PROGRAM_COUNT (sizeof programs / sizeof *programs)

static const uint8_t stack_bytes[] = {0x00, 0xa5};

// The generator's programs map a few pages, and their largest threads have stacks of 64 MiB, of which few are there at once.
#define MOST_MEMORY ((rlim_t)1 << 30)
// None of 5,800 programs that were looked at prints as much as 1 MiB.
#define MOST_OUTPUT ((rlim_t)16 << 20)
// A program waits for each thread before it starts the next.
#define MOST_THREADS 64
#define MOST_TIMEOUTS 5

// How much of the stack is filled. The programs' frames are seldom deeper.
#define FILLED ((size_t)1 << 20)

static void check(int is_right, const char *what) {
    if (is_right) return;
    perror(what);
    exit(1);
}

// ---- What a program can't do

typedef int create_thread(pthread_t *, const pthread_attr_t *, void *(*)(void *), void *);
static create_thread *system_create;
static _Atomic int thread_count;

struct start { void *(*run)(void *); void *argument; };

static void *run_counted(void *p) {
    struct start start = *(struct start *)p;
    free(p);
    void *result = start.run(start.argument);
    atomic_fetch_sub(&thread_count, 1);
    return result;
}

// The runtime calls this in place of the system's.
int pthread_create(pthread_t *thread, const pthread_attr_t *attributes, void *(*run)(void *), void *argument) {
    // No program sends this signal, so it tells what happened.
    if (atomic_fetch_add(&thread_count, 1) >= MOST_THREADS) kill(getpid(), SIGUSR1);
    struct start *start = malloc(sizeof *start);
    if (!start) return ENOMEM;
    *start = (struct start){run, argument};
    int failed = system_create(thread, attributes, run_counted, start);
    if (failed) { free(start); atomic_fetch_sub(&thread_count, 1); }
    return failed;
}

static void limit(int what, rlim_t most) {
    check(!setrlimit(what, &(struct rlimit){most, most}), "setrlimit");
}

static rlim_t mapped_bytes(void) {
    struct mach_task_basic_info info;
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    check(!task_info(mach_task_self(), MACH_TASK_BASIC_INFO, (task_info_t)&info, &count), "task_info");
    return info.virtual_size;
}

// ---- The process of a program

// These would each leave a crash report. A shell gives a program that a signal ended this status.
static void end_quietly(int number) {
    _exit(128 + number);
}

static void (*runtime_on_fault)(int, siginfo_t *, void *);

// The runtime ends a program whose stack has overflowed, and comes back from any other fault.
static void on_fault(int number, siginfo_t *info, void *context) {
    runtime_on_fault(number, info, context);
    _exit(128 + number);
}

static void catch_signals(void) {
    static const int ends[] = {SIGILL, SIGTRAP, SIGABRT, SIGFPE, SIGSYS};
    for (size_t i = 0; i < sizeof ends / sizeof *ends; i++) {
        struct sigaction action = {.sa_handler = end_quietly, .sa_flags = SA_ONSTACK};
        check(!sigaction(ends[i], &action, NULL), "sigaction");
    }
    struct sigaction faults;
    check(!sigaction(SIGSEGV, NULL, &faults), "sigaction");
    runtime_on_fault = faults.sa_sigaction;
    faults.sa_sigaction = on_fault;
    check(!sigaction(SIGSEGV, &faults, NULL) && !sigaction(SIGBUS, &faults, NULL), "sigaction");
}

__attribute__((noinline)) static void fill_stack(uint8_t byte) {
    uint8_t bytes[FILLED];
    memset(bytes, byte, sizeof bytes);
    __asm__ volatile("" : : "r"(bytes) : "memory");
}

// This does what `main` in `runtime/start.c` does, but for the program's arguments. These programs read none.
__attribute__((noreturn)) static void become(const struct program *program, uint8_t byte, int input, int output, rlim_t seconds) {
    int nothing = open("/dev/null", O_RDWR);
    check(nothing >= 0 && dup2(input < 0 ? nothing : input, 0) == 0 && dup2(output, 1) == 1 && dup2(nothing, 2) == 2, "dup2");
    limit(RLIMIT_CORE, 0);
    limit(RLIMIT_FSIZE, MOST_OUTPUT);
    limit(RLIMIT_AS, mapped_bytes() + MOST_MEMORY);
    // This holds even if the process that waits for this one is gone.
    limit(RLIMIT_CPU, seconds);
    struct fault_stack own;
    signal(SIGPIPE, SIG_IGN);
    rattle_catch_overflows();
    rattle_watch_stack(&own);
    catch_signals();
    rattle_begin_main();
    fill_stack(byte);
    _exit(program->main());
}

// Opens what a program reads. Without a file for it this gives -1.
static int open_input(const char *inputs, const struct program *program) {
    char path[PATH_MAX];
    int length = snprintf(path, sizeof path, "%s/%s.input", inputs, program->name);
    check(length > 0 && (size_t)length < sizeof path, inputs);
    int input = open(path, O_RDONLY | O_CLOEXEC);
    check(input >= 0 || errno == ENOENT, path);
    return input;
}

// ---- Waiting for it

enum { TIME = 1000, OUTPUT, THREADS, SKIPPED };

static const char *const reasons[] = {"time", "output", "threads", "skipped"};

// Runs a program, and gives how it ended. Its output is then all that is in the file.
static int run(const struct program *program, uint8_t byte, const char *inputs, int output, int seconds) {
    // All programs add to the end, but macOS takes the position after the last write of the one before for that end when it
    // looks at the limit.
    check(!ftruncate(output, 0) && lseek(output, 0, SEEK_SET) == 0, "emptying the output");
    // Only the program's process has the other end, which closes when it ends.
    int life[2];
    check(!pipe(life), "pipe");
    int input = open_input(inputs, program);
    pid_t child = fork();
    check(child >= 0, "fork");
    if (child == 0) {
        close(life[0]);
        become(program, byte, input, output, (rlim_t)seconds);
    }
    close(life[1]);
    if (input >= 0) close(input);
    int ended;
    do ended = poll(&(struct pollfd){.fd = life[0], .events = POLLIN}, 1, seconds * 1000);
    while (ended < 0 && errno == EINTR);
    check(ended >= 0, "poll");
    close(life[0]);
    if (ended == 0) kill(child, SIGKILL);
    int status;
    check(waitpid(child, &status, 0) == child, "waitpid");
    if (ended == 0) return TIME;
    if (WIFEXITED(status)) return WEXITSTATUS(status);
    switch (WTERMSIG(status)) {
    case SIGXCPU: return TIME;
    case SIGXFSZ: return OUTPUT;
    case SIGUSR1: return THREADS;
    default: return 128 + WTERMSIG(status);
    }
}

static void report(FILE *results, const struct program *program, uint8_t byte, int ended, int output) {
    off_t size = ended == SKIPPED ? 0 : lseek(output, 0, SEEK_END);
    fprintf(results, "%s %02x ", program->name, byte);
    if (ended >= TIME) fputs(reasons[ended - TIME], results);
    else fprintf(results, "%d", ended);
    fprintf(results, " %lld\n", size);
    static char bytes[1 << 16];
    for (off_t at = 0; at < size;) {
        ssize_t count = pread(output, bytes, sizeof bytes, at);
        check(count > 0 && fwrite(bytes, 1, (size_t)count, results) == (size_t)count, "copying an output");
        at += count;
    }
}

int main(int argc, char **argv) {
    int seconds = argc == 4 ? atoi(argv[2]) : 0;
    if (seconds <= 0) { fputs("usage: batch RESULTS SECONDS INPUTS\n", stderr); return 2; }
    system_create = (create_thread *)dlsym(RTLD_NEXT, "pthread_create");
    check(system_create != NULL, "dlsym");
    FILE *results = fopen(argv[1], "w");
    check(results != NULL, argv[1]);
    char name[] = "/tmp/vega-mir-XXXXXX";
    int output = mkostemp(name, O_APPEND);
    check(output >= 0 && !unlink(name), name);

    int timeouts = 0;
    for (size_t i = 0; i < PROGRAM_COUNT; i++) {
        for (size_t j = 0; j < sizeof stack_bytes; j++) {
            int ended = timeouts < MOST_TIMEOUTS ? run(&programs[i], stack_bytes[j], argv[3], output, seconds) : SKIPPED;
            report(results, &programs[i], stack_bytes[j], ended, output);
            if (ended == TIME) { timeouts++; break; }
        }
    }
    check(!fclose(results), argv[1]);
}
