// The one program that has all of the tests. Its argument names the test that it runs, and its exit code tells the outcome.

#include "test.h"

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

void fail(const char *file, int line, const char *what, int64_t got, int64_t wanted) {
    fprintf(stderr, "%s:%d: %s is %lld (0x%llx), not %lld (0x%llx)\n", file, line, what, got, got, wanted, wanted);
    _Exit(1);
}

int64_t make_file(const char *path, const char *text) {
    int64_t fd = rattle_sys_openat(HERE, AT(path), 0x80342 /* O_RDWR, O_CREAT, O_NOCTTY, O_TRUNC, O_CLOEXEC */, 0644);
    HOLDS(fd >= 0);
    IS(rattle_sys_write(fd, AT(text), (int64_t)strlen(text)), strlen(text));
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    return fd;
}

// ---- Failures that can't be had for real

static int failing_command = -1, failing_error, full_saves;
void fail_fcntl(int command, int error) { failing_command = error ? command : -1; failing_error = error; }
int count_full_saves(void) { return full_saves; }

// The runtime's calls come here, since the linker prefers a program's own function to a library's.
int fcntl(int fd, int command, ...) {
    if (command == F_FULLFSYNC) full_saves++;
    if (command == failing_command) { errno = failing_error; return -1; }
    static _Atomic(int (*)(int, int, ...)) real;
    if (!real) real = (int (*)(int, int, ...))dlsym(RTLD_NEXT, "fcntl");
    if (command != F_SETFL && command != F_SETFD && command != F_DUPFD && command != F_DUPFD_CLOEXEC) return real(fd, command);
    va_list rest;
    va_start(rest, command);
    int argument = va_arg(rest, int);
    va_end(rest);
    return real(fd, command, argument);
}

// ---- Memory and threads

struct memory measure_memory(void) {
    task_vm_info_data_t info;
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    IS(task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count), KERN_SUCCESS);
    return (struct memory){info.phys_footprint, info.virtual_size};
}

struct job { void (*body)(int); int index; _Atomic uint32_t *left; };
static void run_job(void *p) {
    struct job *job = p;
    job->body(job->index);
    // The array of jobs may be gone once this is 0.
    _Atomic uint32_t *left = job->left;
    if (atomic_fetch_sub(left, 1) == 1) rattle_wake((uint32_t *)left, 1);
}
void run_threads(int count, void (*body)(int)) {
    static _Atomic uint32_t left;
    struct job jobs[64];
    HOLDS(count <= 64);
    left = (uint32_t)count;
    for (int i = 0; i < count; i++) { jobs[i] = (struct job){body, i, &left}; IS(rattle_spawn(run_job, &jobs[i], 0), 1); }
    for (uint32_t now; (now = left);) rattle_wait((uint32_t *)&left, now, 0, 0);
}

unsigned char rattle_main(void) {
    static const struct { const char *name; void (*run)(void); } all[] = {
#define ENTRY(name) {#name, test_##name},
        ALL_TESTS(ENTRY)
    };
    char **arguments = (char **)rattle_input_bounds[3];
    if (!arguments[1]) {
        for (size_t i = 0; i < sizeof all / sizeof *all; i++) puts(all[i].name);
        return 0;
    }
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) if (!strcmp(all[i].name, arguments[1])) { all[i].run(); return 0; }
    fprintf(stderr, "no test has the name %s\n", arguments[1]);
    return 2;
}
