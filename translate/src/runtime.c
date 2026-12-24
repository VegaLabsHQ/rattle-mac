// What a compiled program needs from macOS: a start, threads, pages, futexes and system calls.
//
// The standard library is written for Linux. So each call here takes Linux's arguments and structs, as on
// x86-64, and answers as the kernel would, with a negative error number of Linux's. `emit.rs` searches this
// file for `CALL(name`, so a program that needs any other call gets `ENOSYS` from it, and a note at its build.

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <os/os_sync_wait_on_address.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/sysctl.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>

extern unsigned char rattle_main(void);
extern ssize_t __getdirentries64(int, void *, size_t, off_t *);

// ---- Starting and stopping

// Pointers to the first argument, the first variable and the end of their strings. Then the same three for
// the lists of their addresses. Each list ends with a null.
uintptr_t rattle_input_bounds[6];

static char *copy_list(char **from, uintptr_t **list, char *text) {
    for (; *from; from++) {
        *(*list)++ = (uintptr_t)text;
        text = stpcpy(text, *from) + 1;
    }
    *(*list)++ = 0;
    return text;
}

static void record_inputs(char **args, char **env) {
    size_t count = 2, bytes = 0;
    for (char **p = args; *p; p++) count++, bytes += strlen(*p) + 1;
    for (char **p = env; *p; p++) count++, bytes += strlen(*p) + 1;
    uintptr_t *list = malloc(count * 8 + bytes + 1);
    char *text = (char *)(list + count);
    rattle_input_bounds[0] = (uintptr_t)text;
    rattle_input_bounds[3] = (uintptr_t)list;
    text = copy_list(args, &list, text);
    rattle_input_bounds[1] = (uintptr_t)text;
    rattle_input_bounds[4] = (uintptr_t)list;
    text = copy_list(env, &list, text);
    rattle_input_bounds[2] = (uintptr_t)text;
    rattle_input_bounds[5] = (uintptr_t)list;
}

// MIR's kinds of abort. A panic has already printed its message, and ends with SIGILL as on x86-64. To run out of
// something ends with SIGTRAP, so that it can't be mistaken for a panic.
__attribute__((noreturn, cold)) void rattle_abort(int kind) {
    static const char *const why[] = {"", "the stack overflowed", "the heap overflowed", "a type is too large or too deep", "too many tables"};
    if (kind > 0 && kind < 5) {
        char line[96];
        int n = snprintf(line, sizeof line, "fatal: %s\n", why[kind]);
        write(2, line, (size_t)n);
        __asm__ volatile("brk #1");
    }
    __asm__ volatile("udf #0");
    __builtin_unreachable();
}

// Untouched stack takes no memory.
static size_t main_stack = (size_t)1 << 30, thread_stack = (size_t)64 << 20;

// A stack ends at a guard, whose faults come here, on a stack of their own.
static void on_fault(int signal_number, siginfo_t *info, void *context) {
    (void)context;
    char *end = (char *)pthread_get_stackaddr_np(pthread_self()) - pthread_get_stacksize_np(pthread_self());
    char *at = info->si_addr;
    if (at < end + 0x4000 && at >= end - (1 << 20)) rattle_abort(1);
    // Anything else is as it would have been, when the instruction runs again.
    signal(signal_number, SIG_DFL);
}
static void catch_overflow(void *stack, size_t size) {
    stack_t own = {.ss_sp = stack, .ss_size = size};
    sigaltstack(&own, NULL);
}
#define FAULT_STACK 32768

static void *run_main(void *unused) {
    (void)unused;
    static char stack[FAULT_STACK];
    catch_overflow(stack, sizeof stack);
    exit(rattle_main());
}

int main(int argc, char **argv, char **env) {
    (void)argc;
    signal(SIGPIPE, SIG_IGN);
    struct sigaction action = {.sa_sigaction = on_fault, .sa_flags = SA_SIGINFO | SA_ONSTACK};
    sigaction(SIGSEGV, &action, NULL);
    sigaction(SIGBUS, &action, NULL);
    record_inputs(argv, env);
    pthread_attr_t attributes;
    pthread_attr_init(&attributes);
    pthread_attr_setstacksize(&attributes, main_stack);
    pthread_t thread;
    if (pthread_create(&thread, &attributes, run_main, NULL)) rattle_abort(1);
    pthread_join(thread, NULL);
}

struct start { void (*entry)(void *); void *argument; };

static void *run_thread(void *p) {
    struct start start = *(struct start *)p;
    free(p);
    void *stack = malloc(FAULT_STACK);
    if (stack) catch_overflow(stack, FAULT_STACK);
    start.entry(start.argument);
    sigaltstack(&(stack_t){.ss_flags = SS_DISABLE}, NULL);
    free(stack);
    return NULL;
}

unsigned char rattle_spawn(void (*entry)(void *), void *argument, uint64_t size) {
    struct start *start = malloc(sizeof *start);
    if (!start) return 0;
    *start = (struct start){entry, argument};
    if (size == 0) size = thread_stack;
    if (size < 1 << 20) size = 1 << 20;
    size = (size + 0x3fff) & ~(uint64_t)0x3fff;
    pthread_attr_t attributes;
    pthread_attr_init(&attributes);
    pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED);
    pthread_t thread;
    int failed = pthread_attr_setstacksize(&attributes, size) || pthread_create(&thread, &attributes, run_thread, start);
    pthread_attr_destroy(&attributes);
    if (failed) free(start);
    return !failed;
}

// ---- Sleeping and waking

// It may return early, and it does nothing if the word no longer holds what is expected.
void rattle_wait(uint32_t *word, uint32_t expected, int has_timeout, uint64_t nanoseconds) {
    if (!has_timeout) os_sync_wait_on_address(word, expected, 4, OS_SYNC_WAIT_ON_ADDRESS_NONE);
    else if (nanoseconds == 0) sched_yield();
    else os_sync_wait_on_address_with_timeout(word, expected, 4, OS_SYNC_WAIT_ON_ADDRESS_NONE, OS_CLOCK_MACH_ABSOLUTE_TIME, nanoseconds);
}

void rattle_wake(uint32_t *word, uint32_t count) {
    // More than a few are as well woken together, since a wait may end for no reason.
    if (count > 8) { os_sync_wake_by_address_all(word, 4, OS_SYNC_WAKE_BY_ADDRESS_NONE); return; }
    while (count-- > 0) if (os_sync_wake_by_address_any(word, 4, OS_SYNC_WAKE_BY_ADDRESS_NONE)) return;
}

// ---- Pages

void *rattle_map_pages(uint64_t size) {
    void *p = mmap(NULL, size ? size : 1, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    return p == MAP_FAILED ? NULL : p;
}
void rattle_unmap_pages(void *p, uint64_t size) { if (size) munmap(p, size); }
// macOS can't move pages, and a program has to cope with a refusal.
void *rattle_remap_pages(void *p, uint64_t size, uint64_t new_size) { (void)p; (void)size; (void)new_size; return NULL; }

// ---- System calls

static int linux_error(int own) {
    // Up to ERANGE, the numbers agree but for EDEADLK.
    static const int others[][2] = {{EDEADLK, 35}, {EAGAIN, 11}, {EINPROGRESS, 115}, {EALREADY, 114}, {ENOTSOCK, 88}, {EDESTADDRREQ, 89},
        {EMSGSIZE, 90}, {EPROTOTYPE, 91}, {ENOPROTOOPT, 92}, {EPROTONOSUPPORT, 93}, {ENOTSUP, 95}, {EOPNOTSUPP, 95}, {EAFNOSUPPORT, 97},
        {EADDRINUSE, 98}, {EADDRNOTAVAIL, 99}, {ENETDOWN, 100}, {ENETUNREACH, 101}, {ENETRESET, 102}, {ECONNABORTED, 103}, {ECONNRESET, 104},
        {ENOBUFS, 105}, {EISCONN, 106}, {ENOTCONN, 107}, {ETIMEDOUT, 110}, {ECONNREFUSED, 111}, {EHOSTDOWN, 112}, {EHOSTUNREACH, 113},
        {ELOOP, 40}, {ENAMETOOLONG, 36}, {ENOTEMPTY, 39}, {EDQUOT, 122}, {ESTALE, 116}, {ENOLCK, 37}, {ENOSYS, 38}, {EOVERFLOW, 75},
        {ECANCELED, 125}, {EILSEQ, 84}, {EPROTO, 71}};
    for (size_t i = 0; i < sizeof others / sizeof *others; i++) if (others[i][0] == own) return others[i][1];
    return own <= ERANGE ? own : 22;
}
static int64_t failure(void) { return -linux_error(errno); }

#define CALL(name, ...) int64_t rattle_sys_##name(__VA_ARGS__)
#define ANSWER(x) do { int64_t r = (int64_t)(x); return r < 0 ? failure() : r; } while (0)

static int directory(int64_t fd) { return (int)fd == -100 ? AT_FDCWD : (int)fd; }

CALL(read, int64_t fd, void *to, size_t n) { ANSWER(read((int)fd, to, n)); }
CALL(write, int64_t fd, const void *from, size_t n) { ANSWER(write((int)fd, from, n)); }
CALL(pread64, int64_t fd, void *to, size_t n, off_t at) { ANSWER(pread((int)fd, to, n, at)); }
CALL(pwrite64, int64_t fd, const void *from, size_t n, off_t at) { ANSWER(pwrite((int)fd, from, n, at)); }
CALL(readv, int64_t fd, const struct iovec *list, int64_t n) { ANSWER(readv((int)fd, list, (int)n)); }
CALL(writev, int64_t fd, const struct iovec *list, int64_t n) { ANSWER(writev((int)fd, list, (int)n)); }
CALL(close, int64_t fd) { ANSWER(close((int)fd)); }
CALL(lseek, int64_t fd, off_t to, int64_t from) { ANSWER(lseek((int)fd, to, (int)from)); }
CALL(ftruncate, int64_t fd, off_t size) { ANSWER(ftruncate((int)fd, size)); }
CALL(fsync, int64_t fd) { ANSWER(fsync((int)fd)); }
CALL(report, const void *text, size_t n) { ANSWER(write(2, text, n)); }
CALL(fdatasync, int64_t fd) { ANSWER(fsync((int)fd)); }
CALL(sync, void) { sync(); return 0; }
CALL(truncate, const char *path, off_t size) { ANSWER(truncate(path, size)); }
CALL(flock, int64_t fd, int64_t how) { ANSWER(flock((int)fd, (int)how)); }
CALL(chdir, const char *path) { ANSWER(chdir(path)); }
CALL(umask, int64_t mode) { return umask((mode_t)mode); }
CALL(access, const char *path, int64_t mode) { ANSWER(access(path, (int)mode)); }
CALL(chmod, const char *path, int64_t mode) { ANSWER(chmod(path, (mode_t)mode)); }
CALL(fchmod, int64_t fd, int64_t mode) { ANSWER(fchmod((int)fd, (mode_t)mode)); }
CALL(readlink, const char *path, char *to, int64_t n) { ANSWER(readlink(path, to, (size_t)n)); }
CALL(link, const char *from, const char *to) { ANSWER(linkat(AT_FDCWD, from, AT_FDCWD, to, 0)); }
CALL(symlink, const char *from, const char *to) { ANSWER(symlink(from, to)); }
CALL(getppid, void) { return getppid(); }
CALL(getuid, void) { return getuid(); }
CALL(geteuid, void) { return geteuid(); }
CALL(getgid, void) { return getgid(); }
CALL(getegid, void) { return getegid(); }
CALL(gettid, void) { uint64_t id; pthread_threadid_np(NULL, &id); return (int64_t)(id & 0x7fffffff); }
CALL(getpid, void) { return getpid(); }
CALL(getrandom, void *to, size_t n, int64_t flags) { (void)flags; arc4random_buf(to, n); return (int64_t)n; }
CALL(exit_group, int64_t status) { exit((int)status); }
CALL(getcwd, char *to, size_t n) { return getcwd(to, n) ? (int64_t)strlen(to) + 1 : failure(); }

CALL(openat, int64_t fd, const char *path, int64_t flags, int64_t mode) {
    int own = (int)flags & 3;
    static const int pairs[][2] = {{0x40, O_CREAT}, {0x80, O_EXCL}, {0x200, O_TRUNC}, {0x400, O_APPEND}, {0x800, O_NONBLOCK},
        {0x10000, O_DIRECTORY}, {0x20000, O_NOFOLLOW}, {0x80000, O_CLOEXEC}};
    for (size_t i = 0; i < sizeof pairs / sizeof *pairs; i++) if (flags & pairs[i][0]) own |= pairs[i][1];
    ANSWER(openat(directory(fd), path, own, (int)mode));
}
CALL(open, const char *path, int64_t flags, int64_t mode) { return rattle_sys_openat(-100, path, flags, mode); }
CALL(mkdir, const char *path, int64_t mode) { ANSWER(mkdir(path, (mode_t)mode)); }
CALL(unlinkat, int64_t fd, const char *path, int64_t flags) { ANSWER(unlinkat(directory(fd), path, flags & 0x200 ? AT_REMOVEDIR : 0)); }
CALL(unlink, const char *path) { ANSWER(unlink(path)); }
CALL(rmdir, const char *path) { ANSWER(rmdir(path)); }
CALL(rename, const char *from, const char *to) { ANSWER(rename(from, to)); }
CALL(renameat2, int64_t a, const char *from, int64_t b, const char *to, int64_t flags) {
    unsigned own = (flags & 1 ? RENAME_EXCL : 0) | (flags & 2 ? RENAME_SWAP : 0);
    ANSWER(renameatx_np(directory(a), from, directory(b), to, own));
}

CALL(readlinkat, int64_t fd, const char *path, char *to, int64_t n) { ANSWER(readlinkat(directory(fd), path, to, (size_t)n)); }
CALL(mkdirat, int64_t fd, const char *path, int64_t mode) { ANSWER(mkdirat(directory(fd), path, (mode_t)mode)); }
CALL(symlinkat, const char *from, int64_t fd, const char *to) { ANSWER(symlinkat(from, directory(fd), to)); }
CALL(linkat, int64_t a, const char *from, int64_t b, const char *to, int64_t flags) {
    ANSWER(linkat(directory(a), from, directory(b), to, flags & 0x400 ? AT_SYMLINK_FOLLOW : 0));
}
CALL(renameat, int64_t a, const char *from, int64_t b, const char *to) { ANSWER(renameat(directory(a), from, directory(b), to)); }
CALL(utimensat, int64_t fd, const char *path, const struct timespec *times, int64_t flags) {
    struct timespec own[2];
    if (times) for (int i = 0; i < 2; i++) {
        own[i] = times[i];
        if (times[i].tv_nsec == 0x3fffffff) own[i].tv_nsec = UTIME_NOW;
        if (times[i].tv_nsec == 0x3ffffffe) own[i].tv_nsec = UTIME_OMIT;
    }
    if (!path) ANSWER(futimens((int)fd, times ? own : NULL));
    ANSWER(utimensat(directory(fd), path, times ? own : NULL, flags & 0x100 ? AT_SYMLINK_NOFOLLOW : 0));
}

struct linux_stat {
    uint64_t dev, ino, nlink;
    uint32_t mode, uid, gid, pad;
    uint64_t rdev;
    int64_t size, blksize, blocks;
    struct timespec atime, mtime, ctime;
    int64_t unused[3];
};
_Static_assert(sizeof(struct linux_stat) == 144, "as on x86-64");

static int64_t give_stat(int failed, const struct stat *s, struct linux_stat *to) {
    if (failed) return failure();
    *to = (struct linux_stat){
        .dev = (uint32_t)s->st_dev, .ino = s->st_ino, .nlink = s->st_nlink, .mode = s->st_mode, .uid = s->st_uid, .gid = s->st_gid,
        .rdev = (uint32_t)s->st_rdev, .size = s->st_size, .blksize = s->st_blksize, .blocks = s->st_blocks,
        .atime = s->st_atimespec, .mtime = s->st_mtimespec, .ctime = s->st_ctimespec};
    return 0;
}
CALL(stat, const char *path, struct linux_stat *to) { struct stat s; return give_stat(stat(path, &s), &s, to); }
CALL(lstat, const char *path, struct linux_stat *to) { struct stat s; return give_stat(lstat(path, &s), &s, to); }
CALL(fstat, int64_t fd, struct linux_stat *to) { struct stat s; return give_stat(fstat((int)fd, &s), &s, to); }

// With Linux's AT_EMPTY_PATH, an empty path means the descriptor itself.
static int stat_at(int64_t fd, const char *path, int64_t flags, struct stat *s) {
    if (flags & 0x1000 && !*path) return (int)fd == -100 ? stat(".", s) : fstat((int)fd, s);
    return fstatat(directory(fd), path, s, flags & 0x100 ? AT_SYMLINK_NOFOLLOW : 0);
}
CALL(newfstatat, int64_t fd, const char *path, struct linux_stat *to, int64_t flags) { struct stat s; return give_stat(stat_at(fd, path, flags, &s), &s, to); }

struct linux_statx_time { int64_t seconds; uint32_t nanoseconds; int32_t pad; };
struct linux_statx {
    uint32_t mask, blksize;
    uint64_t attributes;
    uint32_t nlink, uid, gid;
    uint16_t mode, pad;
    uint64_t ino, size, blocks, attributes_mask;
    struct linux_statx_time atime, btime, ctime, mtime;
    uint32_t rdev_major, rdev_minor, dev_major, dev_minor;
    uint64_t rest[14];
};
_Static_assert(sizeof(struct linux_statx) == 256, "as Linux has it");

static struct linux_statx_time statx_time(struct timespec t) { return (struct linux_statx_time){t.tv_sec, (uint32_t)t.tv_nsec, 0}; }

CALL(statx, int64_t fd, const char *path, int64_t flags, int64_t mask, struct linux_statx *to) {
    (void)mask;
    struct stat s;
    if (stat_at(fd, path, flags, &s)) return failure();
    *to = (struct linux_statx){
        .mask = 0xfff, .blksize = (uint32_t)s.st_blksize, .nlink = s.st_nlink, .uid = s.st_uid, .gid = s.st_gid, .mode = s.st_mode,
        .ino = s.st_ino, .size = (uint64_t)s.st_size, .blocks = (uint64_t)s.st_blocks,
        .atime = statx_time(s.st_atimespec), .btime = statx_time(s.st_birthtimespec), .ctime = statx_time(s.st_ctimespec), .mtime = statx_time(s.st_mtimespec),
        .rdev_major = (uint32_t)major(s.st_rdev), .rdev_minor = (uint32_t)minor(s.st_rdev), .dev_major = (uint32_t)major(s.st_dev), .dev_minor = (uint32_t)minor(s.st_dev)};
    return 0;
}

struct linux_dirent { uint64_t ino; int64_t off; uint16_t reclen; uint8_t type; char name[]; } __attribute__((packed));

// Each of Linux's records is no longer than the one that it comes from, so they all fit.
CALL(getdents64, int64_t fd, char *to, size_t size) {
    if (size < sizeof(struct dirent)) return -22;
    if (size > 1 << 20) size = 1 << 20;
    char *own = malloc(size);
    if (!own) return -12;
    off_t base;
    ssize_t n = __getdirentries64((int)fd, own, size, &base);
    int64_t used = n < 0 ? failure() : 0;
    for (ssize_t at = 0; at < n;) {
        struct dirent *d = (struct dirent *)(own + at);
        at += d->d_reclen;
        if (d->d_ino == 0) continue;
        struct linux_dirent *e = (struct linux_dirent *)(to + used);
        size_t length = (sizeof *e + d->d_namlen + 1 + 7) & ~(size_t)7;
        *e = (struct linux_dirent){d->d_ino, (int64_t)d->d_seekoff, (uint16_t)length, d->d_type};
        memset(e->name, 0, length - sizeof *e);
        memcpy(e->name, d->d_name, d->d_namlen);
        used += (int64_t)length;
    }
    free(own);
    return used;
}

CALL(clock_gettime, int64_t which, struct timespec *to) {
    clockid_t own;
    switch (which) {
    case 0: own = CLOCK_REALTIME; break;
    case 1: own = CLOCK_UPTIME_RAW; break;  // like Linux's, it stops while the machine sleeps
    case 2: own = CLOCK_PROCESS_CPUTIME_ID; break;
    case 3: own = CLOCK_THREAD_CPUTIME_ID; break;
    case 4: own = CLOCK_UPTIME_RAW; break;
    case 7: own = CLOCK_MONOTONIC_RAW; break;
    default: return -22;
    }
    ANSWER(clock_gettime(own, to));
}
CALL(nanosleep, const struct timespec *time, struct timespec *left) { ANSWER(nanosleep(time, left)); }

// A bit for each processor, which is all that its callers count.
CALL(sched_getaffinity, int64_t pid, size_t size, unsigned char *mask) {
    (void)pid;
    int count = 1;
    size_t length = sizeof count;
    sysctlbyname("hw.logicalcpu", &count, &length, NULL, 0);
    size_t used = ((size_t)count + 63) / 64 * 8;
    if (size < used) return -22;
    memset(mask, 0, used);
    for (int i = 0; i < count; i++) mask[i / 8] |= (unsigned char)(1 << i % 8);
    return (int64_t)used;
}

// ---- Descriptors and pipes

// Sets what Linux's SOCK_NONBLOCK or O_NONBLOCK and their CLOEXEC ask for, or closes the descriptor.
static int64_t with_flags(int fd, int64_t flags) {
    if (fd < 0) return failure();
    int own = fcntl(fd, F_GETFL);
    int wanted = flags & 0x800 ? own | O_NONBLOCK : own & ~O_NONBLOCK;
    if (fcntl(fd, F_SETFL, wanted) < 0 || fcntl(fd, F_SETFD, flags & 0x80000 ? FD_CLOEXEC : 0) < 0) {
        int64_t error = failure();
        close(fd);
        return error;
    }
    return fd;
}
static int64_t both_with_flags(int fds[2], int64_t flags) {
    int64_t first = with_flags(fds[0], flags), second = with_flags(fds[1], flags);
    if (first >= 0 && second >= 0) return 0;
    if (first >= 0) close(fds[0]);
    if (second >= 0) close(fds[1]);
    return first < 0 ? first : second;
}
CALL(pipe2, int *fds, int64_t flags) {
    int own[2];
    if (pipe(own)) return failure();
    int64_t r = both_with_flags(own, flags);
    if (r == 0) memcpy(fds, own, sizeof own);
    return r;
}
CALL(pipe, int *fds) { return rattle_sys_pipe2(fds, 0); }
CALL(dup, int64_t fd) { ANSWER(dup((int)fd)); }
CALL(dup2, int64_t from, int64_t to) { ANSWER(dup2((int)from, (int)to)); }
CALL(dup3, int64_t from, int64_t to, int64_t flags) {
    if (from == to) return -22;
    int fd = dup2((int)from, (int)to);
    if (fd < 0) return failure();
    if (flags & 0x80000) fcntl(fd, F_SETFD, FD_CLOEXEC);
    return fd;
}
// The second argument of each is Linux's number for what its name says.
CALL(fcntl_dupfd, int64_t fd, int64_t how, int64_t least) { (void)how; ANSWER(fcntl((int)fd, F_DUPFD, (int)least)); }
CALL(fcntl_dupfd_cloexec, int64_t fd, int64_t how, int64_t least) { (void)how; ANSWER(fcntl((int)fd, F_DUPFD_CLOEXEC, (int)least)); }
CALL(fcntl_getfd, int64_t fd, int64_t how) { (void)how; ANSWER(fcntl((int)fd, F_GETFD)); }
CALL(fcntl_setfd, int64_t fd, int64_t how, int64_t flags) { (void)how; ANSWER(fcntl((int)fd, F_SETFD, (int)flags)); }
CALL(fcntl_getfl, int64_t fd, int64_t how) {
    (void)how;
    int own = fcntl((int)fd, F_GETFL);
    if (own < 0) return failure();
    return (own & 3) | (own & O_APPEND ? 0x400 : 0) | (own & O_NONBLOCK ? 0x800 : 0);
}
CALL(ioctl_fionbio, int64_t fd, int64_t how, const int *on) { (void)how; int own = *on; ANSWER(ioctl((int)fd, FIONBIO, &own)); }
CALL(ioctl_fionread, int64_t fd, int64_t how, int *to) { (void)how; ANSWER(ioctl((int)fd, FIONREAD, to)); }
CALL(ioctl_tiocgwinsz, int64_t fd, int64_t how, struct winsize *to) { (void)how; ANSWER(ioctl((int)fd, TIOCGWINSZ, to)); }

// ---- Sockets

// Linux's addresses have two bytes for the family, where macOS has the length and then the family.
static socklen_t own_address(struct sockaddr_storage *own, const void *from, int64_t size) {
    memset(own, 0, sizeof *own);
    if (size > (int64_t)sizeof *own) size = sizeof *own;
    if (size < 2) return 0;
    memcpy(own, from, (size_t)size);
    uint16_t family;
    memcpy(&family, from, 2);
    own->ss_family = family == 10 ? AF_INET6 : (sa_family_t)family;
    own->ss_len = (uint8_t)size;
    return (socklen_t)size;
}
static void give_address(struct sockaddr_storage *own, socklen_t size, void *to, uint32_t *room) {
    uint16_t family = own->ss_family == AF_INET6 ? 10 : own->ss_family;
    if (own->ss_family == AF_UNIX) {
        // Linux counts the path with its zero, or nothing for a socket with no name.
        size_t length = size > 2 ? strnlen((char *)own + 2, size - 2) : 0;
        size = (socklen_t)(length ? 2 + length + 1 : 2);
    }
    memcpy(own, &family, 2);
    memcpy(to, own, size < *room ? size : *room);
    *room = size;
}
static int own_family(int64_t family) { return family == 10 ? AF_INET6 : (int)family; }
static int own_message(int64_t flags) {
    return (int)(flags & 3) | (flags & 0x20 ? MSG_TRUNC : 0) | (flags & 0x40 ? MSG_DONTWAIT : 0) | (flags & 0x100 ? MSG_WAITALL : 0);
}

CALL(socket, int64_t family, int64_t type, int64_t protocol) { return with_flags(socket(own_family(family), (int)(type & 15), (int)protocol), type); }
CALL(socketpair, int64_t family, int64_t type, int64_t protocol, int *fds) {
    int own[2];
    if (socketpair(own_family(family), (int)(type & 15), (int)protocol, own)) return failure();
    int64_t r = both_with_flags(own, type);
    if (r == 0) memcpy(fds, own, sizeof own);
    return r;
}
CALL(bind, int64_t fd, const void *address, int64_t size) { struct sockaddr_storage own; socklen_t n = own_address(&own, address, size); ANSWER(bind((int)fd, (struct sockaddr *)&own, n)); }
CALL(connect, int64_t fd, const void *address, int64_t size) { struct sockaddr_storage own; socklen_t n = own_address(&own, address, size); ANSWER(connect((int)fd, (struct sockaddr *)&own, n)); }
CALL(listen, int64_t fd, int64_t count) { ANSWER(listen((int)fd, (int)count)); }
CALL(shutdown, int64_t fd, int64_t how) { ANSWER(shutdown((int)fd, (int)how)); }
CALL(accept4, int64_t fd, void *address, uint32_t *room, int64_t flags) {
    struct sockaddr_storage own;
    socklen_t size = sizeof own;
    // An accepted socket inherits O_NONBLOCK here, and doesn't on Linux.
    int64_t r = with_flags(accept((int)fd, (struct sockaddr *)&own, &size), flags);
    if (r >= 0 && address) give_address(&own, size, address, room);
    return r;
}
CALL(accept, int64_t fd, void *address, uint32_t *room) { return rattle_sys_accept4(fd, address, room, 0); }
CALL(accept4_no_address, int64_t fd, int64_t a, int64_t b, int64_t flags) { (void)a; (void)b; return rattle_sys_accept4(fd, NULL, NULL, flags); }
CALL(getsockname, int64_t fd, void *address, uint32_t *room) {
    struct sockaddr_storage own = {0};
    socklen_t size = sizeof own;
    if (getsockname((int)fd, (struct sockaddr *)&own, &size)) return failure();
    give_address(&own, size, address, room);
    return 0;
}
CALL(getpeername, int64_t fd, void *address, uint32_t *room) {
    struct sockaddr_storage own = {0};
    socklen_t size = sizeof own;
    if (getpeername((int)fd, (struct sockaddr *)&own, &size)) return failure();
    give_address(&own, size, address, room);
    return 0;
}
CALL(sendto, int64_t fd, const void *from, size_t n, int64_t flags, const void *address, int64_t size) {
    struct sockaddr_storage own;
    if (!address) ANSWER(send((int)fd, from, n, own_message(flags)));
    socklen_t length = own_address(&own, address, size);
    ANSWER(sendto((int)fd, from, n, own_message(flags), (struct sockaddr *)&own, length));
}
// Linux takes a whole datagram even into an empty buffer, and macOS may leave it there.
static int takes_datagrams(int64_t fd) {
    int type = 0;
    socklen_t size = sizeof type;
    return getsockopt((int)fd, SOL_SOCKET, SO_TYPE, &type, &size) == 0 && type == SOCK_DGRAM;
}
static ssize_t receive(int64_t fd, void *to, size_t n, int flags, struct sockaddr *address, socklen_t *size) {
    char unused;
    if (n || !takes_datagrams(fd)) return recvfrom((int)fd, to, n, flags, address, size);
    return recvfrom((int)fd, &unused, 1, flags, address, size) < 0 ? -1 : 0;
}
CALL(recvfrom, int64_t fd, void *to, size_t n, int64_t flags, void *address, uint32_t *room) {
    struct sockaddr_storage own = {0};
    socklen_t size = sizeof own;
    ssize_t r = receive(fd, to, n, own_message(flags), (struct sockaddr *)&own, &size);
    if (r < 0) return failure();
    if (address) give_address(&own, size, address, room);
    return r;
}
CALL(recvfrom_no_address, int64_t fd, void *to, size_t n, int64_t flags) { ANSWER(receive(fd, to, n, own_message(flags), NULL, NULL)); }
CALL(poll, struct pollfd *all, int64_t count, int64_t milliseconds) { ANSWER(poll(all, (nfds_t)count, (int)milliseconds)); }

// Gives macOS's level and number for Linux's, or -1.
static int own_option(int64_t level, int64_t name, int *to) {
    static const int all[][4] = {
        {1, 2, SOL_SOCKET, SO_REUSEADDR}, {1, 3, SOL_SOCKET, SO_TYPE}, {1, 4, SOL_SOCKET, SO_ERROR}, {1, 6, SOL_SOCKET, SO_BROADCAST},
        {1, 7, SOL_SOCKET, SO_SNDBUF}, {1, 8, SOL_SOCKET, SO_RCVBUF}, {1, 9, SOL_SOCKET, SO_KEEPALIVE}, {1, 13, SOL_SOCKET, SO_LINGER_SEC},
        {1, 15, SOL_SOCKET, SO_REUSEPORT}, {1, 20, SOL_SOCKET, SO_RCVTIMEO}, {1, 21, SOL_SOCKET, SO_SNDTIMEO},
        {6, 1, IPPROTO_TCP, TCP_NODELAY}, {6, 4, IPPROTO_TCP, TCP_KEEPALIVE}, {6, 5, IPPROTO_TCP, TCP_KEEPINTVL}, {6, 6, IPPROTO_TCP, TCP_KEEPCNT},
        {0, 2, IPPROTO_IP, IP_TTL}, {0, 33, IPPROTO_IP, IP_MULTICAST_TTL}, {0, 34, IPPROTO_IP, IP_MULTICAST_LOOP},
        {0, 35, IPPROTO_IP, IP_ADD_MEMBERSHIP}, {0, 36, IPPROTO_IP, IP_DROP_MEMBERSHIP}, {41, 16, IPPROTO_IPV6, IPV6_UNICAST_HOPS},
        {41, 18, IPPROTO_IPV6, IPV6_MULTICAST_HOPS}, {41, 19, IPPROTO_IPV6, IPV6_MULTICAST_LOOP}, {41, 20, IPPROTO_IPV6, IPV6_JOIN_GROUP},
        {41, 21, IPPROTO_IPV6, IPV6_LEAVE_GROUP}, {41, 26, IPPROTO_IPV6, IPV6_V6ONLY}};
    for (size_t i = 0; i < sizeof all / sizeof *all; i++)
        if (all[i][0] == level && all[i][1] == name) { *to = all[i][3]; return all[i][2]; }
    return -1;
}
static int64_t set_option(int64_t fd, int64_t level, int64_t name, const void *from, int64_t size) {
    int own, own_level = own_option(level, name, &own);
    if (own_level < 0) return -92;
    // Linux takes an `int` for these two, and macOS a byte.
    if (own_level == IPPROTO_IP && (own == IP_MULTICAST_TTL || own == IP_MULTICAST_LOOP) && size == 4) {
        unsigned char byte = (unsigned char)*(const int *)from;
        ANSWER(setsockopt((int)fd, own_level, own, &byte, 1));
    }
    ANSWER(setsockopt((int)fd, own_level, own, from, (socklen_t)size));
}
static int64_t get_option(int64_t fd, int64_t level, int64_t name, void *to, uint32_t *room) {
    int own, own_level = own_option(level, name, &own);
    if (own_level < 0) return -92;
    socklen_t size = *room;
    if (getsockopt((int)fd, own_level, own, to, &size)) return failure();
    if (size == 1 && *room >= 4) { *(int *)to = *(unsigned char *)to; size = 4; }
    if (own_level == SOL_SOCKET && own == SO_ERROR) *(int *)to = linux_error(*(int *)to);
    // Where Linux gives 1, macOS gives the option's own bit.
    int is_flag = own_level == SOL_SOCKET && (own == SO_REUSEADDR || own == SO_BROADCAST || own == SO_KEEPALIVE || own == SO_REUSEPORT);
    if (is_flag || (own_level == IPPROTO_TCP && own == TCP_NODELAY)) *(int *)to = *(int *)to != 0;
    *room = size;
    return 0;
}
CALL(setsockopt_reuseaddr, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_broadcast, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_keepalive, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_rcvtimeo, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_sndtimeo, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_nodelay, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_sndbuf, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_rcvbuf, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_reuseport, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_keepidle, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_keepintvl, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_keepcnt, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_linger, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ip_ttl, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ip_multicast_ttl, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ip_multicast_loop, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ipv6_unicast_hops, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ipv6_multicast_hops, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ipv6_multicast_loop, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ipv6_v6only, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ip_add_membership, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ip_drop_membership, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ipv6_add_membership, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(setsockopt_ipv6_drop_membership, int64_t fd, int64_t level, int64_t number, const void *from, int64_t size) { return set_option(fd, level, number, from, size); }
CALL(getsockopt_reuseaddr, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_broadcast, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_keepalive, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_rcvtimeo, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_sndtimeo, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_nodelay, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_sndbuf, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_rcvbuf, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_reuseport, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_keepidle, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_keepintvl, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_keepcnt, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_linger, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ip_ttl, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ip_multicast_ttl, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ip_multicast_loop, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ipv6_unicast_hops, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ipv6_multicast_hops, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ipv6_multicast_loop, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_ipv6_v6only, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_type, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
CALL(getsockopt_error, int64_t fd, int64_t level, int64_t number, void *to, uint32_t *room) { return get_option(fd, level, number, to, room); }
