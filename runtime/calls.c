// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

// Linux's system calls, answered with macOS's.
//
// The standard library is written for Linux. So each call here takes Linux's arguments and structs, as on
// x86-64, and answers as the kernel would, with a negative error number of Linux's. `emit.rs` searches this
// file for `CALL(name`, so this is also the list of the calls that a program may make.
//
// A program's buffers are bytes at any address, and arm64 reads and writes those as x86-64 does. What this file declares
// for them says so, with `aligned(1)`.

#include "runtime.h"

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/attr.h>
#include <sys/file.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/sysctl.h>
#include <sys/uio.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

// What `getattrlistbulk` says that an entry is. The SDK of iOS has no header for it, and the numbers are the same there.
#if __has_include(<sys/vnode.h>)
#include <sys/vnode.h>
#else
enum { VREG = 1, VDIR, VBLK, VCHR, VLNK, VSOCK, VFIFO };
#endif

// ---- Error numbers

// The Linux numbers that this file answers on its own.
enum {
    LINUX_EIO = 5, LINUX_EBADF = 9, LINUX_EAGAIN = 11, LINUX_EFAULT = 14, LINUX_ENOTDIR = 20, LINUX_EISDIR = 21, LINUX_EINVAL = 22, LINUX_ENOTTY = 25,
    LINUX_EMSGSIZE = 90, LINUX_ENOPROTOOPT = 92, LINUX_EOPNOTSUPP = 95,
};

static int linux_error(int own) {
    // Up to ERANGE, the two agree but for EDEADLK.
    static const unsigned char numbers[ELAST + 1] = {
        [EDEADLK] = 35, [EAGAIN] = 11, [EINPROGRESS] = 115, [EALREADY] = 114, [ENOTSOCK] = 88, [EDESTADDRREQ] = 89, [EMSGSIZE] = 90,
        [EPROTOTYPE] = 91, [ENOPROTOOPT] = 92, [EPROTONOSUPPORT] = 93, [ESOCKTNOSUPPORT] = 94, [ENOTSUP] = 95, [EPFNOSUPPORT] = 96,
        [EAFNOSUPPORT] = 97, [EADDRINUSE] = 98, [EADDRNOTAVAIL] = 99, [ENETDOWN] = 100, [ENETUNREACH] = 101, [ENETRESET] = 102,
        [ECONNABORTED] = 103, [ECONNRESET] = 104, [ENOBUFS] = 105, [EISCONN] = 106, [ENOTCONN] = 107, [ESHUTDOWN] = 108,
        [ETOOMANYREFS] = 109, [ETIMEDOUT] = 110, [ECONNREFUSED] = 111, [ELOOP] = 40, [ENAMETOOLONG] = 36, [EHOSTDOWN] = 112,
        [EHOSTUNREACH] = 113, [ENOTEMPTY] = 39, [EUSERS] = 87, [EDQUOT] = 122, [ESTALE] = 116, [EREMOTE] = 66, [ENOLCK] = 37,
        [ENOSYS] = 38, [EOVERFLOW] = 75, [ECANCELED] = 125, [EIDRM] = 43, [ENOMSG] = 42, [EILSEQ] = 84, [EBADMSG] = 74,
        [EMULTIHOP] = 72, [ENODATA] = 61, [ENOLINK] = 67, [ENOSR] = 63, [ENOSTR] = 60, [EPROTO] = 71, [ETIME] = 62,
        [EOPNOTSUPP] = 95, [ENOTRECOVERABLE] = 131, [EOWNERDEAD] = 130,
        // Linux gives its ENODATA for an attribute that isn't there.
        [ENOATTR] = 61,
    };
    if (own > 0 && own <= ELAST && numbers[own]) return numbers[own];
    // Linux has no number for the rest, which come from the system and not from the caller's arguments.
    return own > 0 && own <= ERANGE ? own : LINUX_EIO;
}
static int64_t failure(void) { return -linux_error(errno); }

#define CALL(name, ...) int64_t rattle_sys_##name(__VA_ARGS__)
#define ANSWER(x) do { int64_t r = (int64_t)(x); return r < 0 ? failure() : r; } while (0)

// Linux's number for the current directory is -100. macOS's is -2, which is no descriptor on Linux.
static int directory(int64_t fd) { return (int)fd == -100 ? AT_FDCWD : (int)fd < 0 ? -1 : (int)fd; }

// ---- Reading and writing

// Linux moves at most this many bytes in one call, and answers how many. macOS refuses more than INT_MAX.
#define MOST_MOVED ((size_t)0x7ffff000)
// Both take this many buffers in one call.
#define MOST_BUFFERS 1024

static size_t movable(size_t n) { return n < MOST_MOVED ? n : MOST_MOVED; }

// Copies a list of buffers, up to what one call moves, and gives how many bytes they have. It is negative for a buffer
// that is too large for Linux. macOS refuses an empty list, so that becomes one empty buffer.
static ssize_t copy_buffers(struct iovec *own, const void *list, size_t count) {
    size_t total = 0;
    own[0] = (struct iovec){0};
    memcpy(own, list, count * sizeof *own);
    for (size_t i = 0; i < count; i++) {
        if ((ssize_t)own[i].iov_len < 0) return -1;
        if (own[i].iov_len > MOST_MOVED - total) own[i].iov_len = MOST_MOVED - total;
        total += own[i].iov_len;
    }
    return (ssize_t)total;
}

enum way { READS, WRITES };

// For no bytes, Linux only looks at the descriptor, and macOS might go on to send or take an empty datagram.
static int64_t moves_nothing(int fd, enum way way) {
    int mode = fcntl(fd, F_GETFL);
    if (mode < 0) return failure();
    return (mode & O_ACCMODE) == (way == READS ? O_WRONLY : O_RDONLY) ? -LINUX_EBADF : 0;
}

// `at` is null for the file's own position.
static int64_t move_buffers(enum way way, int64_t fd, const void *list, size_t count, const off_t *at) {
    struct iovec own[MOST_BUFFERS];
    if (count > MOST_BUFFERS) return -LINUX_EINVAL;
    ssize_t total = copy_buffers(own, list, count);
    if (total < 0 || (at && *at < 0)) return -LINUX_EINVAL;
    if (total == 0) return moves_nothing((int)fd, way);
    if (way == READS) ANSWER(at ? preadv((int)fd, own, (int)count, *at) : readv((int)fd, own, (int)count));
    ANSWER(at ? pwritev((int)fd, own, (int)count, *at) : writev((int)fd, own, (int)count));
}

// On macOS, `fsync` leaves the bytes in the drive's own memory, where a loss of power still loses them.
static int64_t save(int64_t fd) {
    if (fcntl((int)fd, F_FULLFSYNC) == 0) return 0;
    switch (errno) {
    // Some file systems and devices don't have it. For what isn't a file, `fsync` knows Linux's error.
    case ENOTSUP: case ENOTTY: case ENODEV: case ENOSYS: case EINVAL: case EBADF: ANSWER(fsync((int)fd));
    // Anything else means that the bytes weren't saved.
    default: return failure();
    }
}

CALL(read, int64_t fd, void *to, size_t n) { ANSWER(read((int)fd, to, movable(n))); }
CALL(write, int64_t fd, const void *from, size_t n) { ANSWER(write((int)fd, from, movable(n))); }
CALL(pread64, int64_t fd, void *to, size_t n, off_t at) { ANSWER(pread((int)fd, to, movable(n), at)); }
CALL(pwrite64, int64_t fd, const void *from, size_t n, off_t at) { ANSWER(pwrite((int)fd, from, movable(n), at)); }
CALL(readv, int64_t fd, const void *list, size_t count) { return move_buffers(READS, fd, list, count, NULL); }
CALL(writev, int64_t fd, const void *list, size_t count) { return move_buffers(WRITES, fd, list, count, NULL); }
CALL(preadv, int64_t fd, const void *list, size_t count, off_t at) { return move_buffers(READS, fd, list, count, &at); }
CALL(pwritev, int64_t fd, const void *list, size_t count, off_t at) { return move_buffers(WRITES, fd, list, count, &at); }

// Linux's options for one call. The first is a hint, and the last asks for no SIGPIPE, which no program here gets.
#define RWF_HIPRI 0x1
#define RWF_DSYNC 0x2
#define RWF_SYNC 0x4
#define RWF_NOSIGNAL 0x100

// macOS can't do the others for one call, and Linux has an error for a file that can't.
static int64_t move_with_options(enum way way, int64_t fd, const void *list, size_t count, off_t at, int64_t options) {
    if (options & ~(RWF_HIPRI | RWF_DSYNC | RWF_SYNC | RWF_NOSIGNAL)) return -LINUX_EOPNOTSUPP;
    int64_t moved = move_buffers(way, fd, list, count, at == -1 ? NULL : &at);
    if (way == READS || moved <= 0 || !(options & (RWF_DSYNC | RWF_SYNC))) return moved;
    int64_t saved = save(fd);
    return saved < 0 ? saved : moved;
}
// The number after the offset is its upper half on 32-bit Linux, and nothing here.
CALL(preadv2, int64_t fd, const void *list, size_t count, off_t at, int64_t unused, int64_t options) { (void)unused; return move_with_options(READS, fd, list, count, at, options); }
CALL(pwritev2, int64_t fd, const void *list, size_t count, off_t at, int64_t unused, int64_t options) { (void)unused; return move_with_options(WRITES, fd, list, count, at, options); }

CALL(close, int64_t fd) { ANSWER(close((int)fd)); }
CALL(lseek, int64_t fd, off_t to, int64_t from) {
    // Linux's 3 finds data and its 4 a hole, and macOS has them the other way around.
    static const int own[] = {SEEK_SET, SEEK_CUR, SEEK_END, SEEK_DATA, SEEK_HOLE};
    if (from < 0 || from > 4) return -LINUX_EINVAL;
    ANSWER(lseek((int)fd, to, own[from]));
}
CALL(ftruncate, int64_t fd, off_t size) { ANSWER(ftruncate((int)fd, size)); }
CALL(fsync, int64_t fd) { return save(fd); }
CALL(report, const void *text, size_t n) { ANSWER(write(2, text, movable(n))); }
CALL(fdatasync, int64_t fd) { return save(fd); }
CALL(sync, void) { sync(); return 0; }
CALL(truncate, const char *path, off_t size) { ANSWER(truncate(path, size)); }
CALL(flock, int64_t fd, int64_t how) { ANSWER(flock((int)fd, (int)how)); }
CALL(chdir, const char *path) { ANSWER(chdir(path)); }
CALL(umask, int64_t mode) { return umask((mode_t)mode & 0777); }
CALL(access, const char *path, int64_t mode) { ANSWER(access(path, (int)mode)); }
CALL(chmod, const char *path, int64_t mode) { ANSWER(chmod(path, (mode_t)mode)); }
CALL(fchmod, int64_t fd, int64_t mode) { ANSWER(fchmod((int)fd, (mode_t)mode)); }
// A number of -1 leaves the owner or the group as it is, on both.
CALL(chown, const char *path, int64_t owner, int64_t group) { ANSWER(chown(path, (uid_t)owner, (gid_t)group)); }
CALL(fchown, int64_t fd, int64_t owner, int64_t group) { ANSWER(fchown((int)fd, (uid_t)owner, (gid_t)group)); }
CALL(lchown, const char *path, int64_t owner, int64_t group) { ANSWER(lchown(path, (uid_t)owner, (gid_t)group)); }
// Linux has a link to the program's own file, which is how the standard library finds it.
static int64_t read_link(int fd, const char *path, char *to, size_t n) {
    if (strcmp(path, "/proc/self/exe")) ANSWER(readlinkat(fd, path, to, n));
    char own[PATH_MAX], real[PATH_MAX];
    uint32_t room = sizeof own;
    if (n == 0) return -LINUX_EINVAL;
    if (_NSGetExecutablePath(own, &room)) return -linux_error(ENAMETOOLONG);
    if (!realpath(own, real)) return failure();
    size_t length = strlen(real);
    if (length > n) length = n;
    memcpy(to, real, length);
    return (int64_t)length;
}
CALL(readlink, const char *path, char *to, int64_t n) { return read_link(AT_FDCWD, path, to, (size_t)n); }
CALL(link, const char *from, const char *to) { ANSWER(linkat(AT_FDCWD, from, AT_FDCWD, to, 0)); }
CALL(symlink, const char *from, const char *to) { ANSWER(symlink(from, to)); }
CALL(getppid, void) { return getppid(); }
CALL(getuid, void) { return getuid(); }
CALL(geteuid, void) { return geteuid(); }
CALL(getgid, void) { return getgid(); }
CALL(getegid, void) { return getegid(); }
// The first thread has the process's number.
CALL(gettid, void) { uint64_t id; if (pthread_main_np()) return getpid(); pthread_threadid_np(NULL, &id); return (int64_t)(id & 0x7fffffff); }
CALL(getpid, void) { return getpid(); }
// The flags choose among sources and whether to wait, and macOS's one source is always ready. Two of them exclude each other.
CALL(getrandom, void *to, size_t n, int64_t flags) { if (flags & ~7 || (flags & 6) == 6) return -LINUX_EINVAL; arc4random_buf(to, n); return (int64_t)n; }
CALL(exit_group, int64_t status) { exit((int)status); }
CALL(getcwd, char *to, size_t n) { return getcwd(to, n) ? (int64_t)strlen(to) + 1 : failure(); }

// Linux's flags for opening a file, and macOS's. Linux takes the one for large files, which means nothing on x86-64.
#define LINUX_O_DSYNC 0x1000
#define LINUX_O_LARGEFILE 0x8000
#define LINUX_O_SYNC 0x101000

CALL(openat, int64_t fd, const char *path, int64_t flags, int64_t mode) {
    // The full `O_SYNC` has the bit of `O_DSYNC` too, so it comes first.
    static const int pairs[][2] = {{0x40, O_CREAT}, {0x80, O_EXCL}, {0x100, O_NOCTTY}, {0x200, O_TRUNC}, {0x400, O_APPEND}, {0x800, O_NONBLOCK},
        {LINUX_O_SYNC, O_SYNC}, {LINUX_O_DSYNC, O_DSYNC}, {LINUX_O_LARGEFILE, 0}, {0x10000, O_DIRECTORY}, {0x20000, O_NOFOLLOW}, {0x80000, O_CLOEXEC}};
    int own = (int)flags & O_ACCMODE;
    int64_t rest = flags & ~(int64_t)O_ACCMODE;
    for (size_t i = 0; i < sizeof pairs / sizeof *pairs; i++) if ((rest & pairs[i][0]) == pairs[i][0]) { own |= pairs[i][1]; rest &= ~(int64_t)pairs[i][0]; }
    if (rest) return -LINUX_EINVAL;
    ANSWER(openat(directory(fd), path, own, (int)mode));
}
CALL(open, const char *path, int64_t flags, int64_t mode) { return rattle_sys_openat(-100, path, flags, mode); }
CALL(mkdir, const char *path, int64_t mode) { ANSWER(mkdir(path, (mode_t)mode)); }
CALL(unlinkat, int64_t fd, const char *path, int64_t flags) {
    if (flags & ~0x200) return -LINUX_EINVAL;
    if (unlinkat(directory(fd), path, flags ? AT_REMOVEDIR : 0) == 0) return 0;
    // For a directory, macOS says that it isn't permitted, and Linux why.
    int error = errno;
    struct stat s;
    if (!flags && error == EPERM && fstatat(directory(fd), path, &s, AT_SYMLINK_NOFOLLOW) == 0 && S_ISDIR(s.st_mode)) return -LINUX_EISDIR;
    return -linux_error(error);
}
CALL(unlink, const char *path) { return rattle_sys_unlinkat(-100, path, 0); }
CALL(rmdir, const char *path) { ANSWER(rmdir(path)); }
CALL(rename, const char *from, const char *to) { ANSWER(rename(from, to)); }
CALL(renameat2, int64_t a, const char *from, int64_t b, const char *to, int64_t flags) {
    if (flags & ~3) return -LINUX_EINVAL;
    unsigned own = (flags & 1 ? RENAME_EXCL : 0) | (flags & 2 ? RENAME_SWAP : 0);
    ANSWER(renameatx_np(directory(a), from, directory(b), to, own));
}

CALL(readlinkat, int64_t fd, const char *path, char *to, int64_t n) { return read_link(directory(fd), path, to, (size_t)n); }
CALL(mkdirat, int64_t fd, const char *path, int64_t mode) { ANSWER(mkdirat(directory(fd), path, (mode_t)mode)); }
CALL(symlinkat, const char *from, int64_t fd, const char *to) { ANSWER(symlinkat(from, directory(fd), to)); }
CALL(linkat, int64_t a, const char *from, int64_t b, const char *to, int64_t flags) {
    if (flags & ~0x400) return -LINUX_EINVAL;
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
    // With Linux's AT_EMPTY_PATH, an empty path means the descriptor itself.
    if (flags & 0x1000 && !*path) {
        if (directory(fd) != AT_FDCWD) ANSWER(futimens((int)fd, times ? own : NULL));
        path = ".";
    }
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

// As Linux numbers a device, and as `statx` has the standard library put it together.
static uint64_t linux_device(dev_t own) {
    // macOS has 8 bits for the first number, and 24 for the second.
    uint64_t kind = (uint32_t)major(own), unit = (uint32_t)minor(own);
    return (unit >> 8) << 20 | kind << 8 | (unit & 0xff);
}

static int64_t give_stat(int failed, const struct stat *s, struct linux_stat *to) {
    if (failed) return failure();
    *to = (struct linux_stat){
        .dev = linux_device(s->st_dev), .ino = s->st_ino, .nlink = s->st_nlink, .mode = s->st_mode, .uid = s->st_uid, .gid = s->st_gid,
        .rdev = linux_device(s->st_rdev), .size = s->st_size, .blksize = s->st_blksize, .blocks = s->st_blocks,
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

// ---- Listing a directory

struct linux_dirent { uint64_t ino; int64_t off; uint16_t reclen; uint8_t type; char name[]; } __attribute__((packed));

// What `getattrlistbulk` gives for each entry, before its name.
struct own_entry {
    uint32_t size;
    attribute_set_t given;
    uint32_t error;
    attrreference_t name;
    fsobj_type_t type;
    uint64_t inode;
} __attribute__((packed));

// Linux's records have no more padding and fewer fields, so each fits where macOS's was.
_Static_assert(sizeof(struct linux_dirent) + 8 <= sizeof(struct own_entry), "a record is no longer than its source");

// The position of a directory whose list has ended. macOS leaves an empty one at 0, which is where a list starts.
#define LIST_ENDED INT64_MAX

static size_t give_entry(char *to, uint64_t inode, uint8_t type, const char *name, size_t length) {
    size_t size = (sizeof(struct linux_dirent) + length + 1 + 7) & ~(size_t)7;
    // macOS doesn't tell where an entry is, so this is a place that `lseek` refuses.
    struct linux_dirent entry = {.ino = inode, .off = -1, .reclen = (uint16_t)size, .type = type};
    memmove(to + sizeof entry, name, length);
    memcpy(to, &entry, sizeof entry);
    memset(to + sizeof entry + length, 0, size - sizeof entry - length);
    return size;
}

CALL(getdents64, int64_t fd, char *to, size_t size) {
    // Linux's kinds of file. It doesn't say what the others are, as a file system may.
    static const uint8_t types[] = {[VREG] = 8, [VDIR] = 4, [VBLK] = 6, [VCHR] = 2, [VLNK] = 10, [VSOCK] = 12, [VFIFO] = 1};
    struct stat self, parent;
    if (fstat((int)fd, &self)) return failure();
    if (!S_ISDIR(self.st_mode)) return -LINUX_ENOTDIR;
    off_t at = lseek((int)fd, 0, SEEK_CUR);
    if (at < 0) return failure();
    if (at == LIST_ENDED) return 0;

    size_t used = 0;
    if (at == 0) {
        // macOS leaves these two out.
        if (size < 48) return -LINUX_EINVAL;
        used = give_entry(to, self.st_ino, types[VDIR], ".", 1);
        used += give_entry(to + used, fstatat((int)fd, "..", &parent, 0) ? self.st_ino : parent.st_ino, types[VDIR], "..", 2);
    }

    struct attrlist wanted = {.bitmapcount = ATTR_BIT_MAP_COUNT,
        .commonattr = ATTR_CMN_RETURNED_ATTRS | ATTR_CMN_ERROR | ATTR_CMN_NAME | ATTR_CMN_OBJTYPE | ATTR_CMN_FILEID};
    // The option gives every field a place, even one that a file system doesn't have.
    int count = getattrlistbulk((int)fd, &wanted, to + used, movable(size - used), FSOPT_PACK_INVAL_ATTRS);
    // Linux has another number for a buffer that is too small.
    if (count < 0) return errno == ERANGE ? -LINUX_EINVAL : failure();
    if (count == 0 && at == 0 && lseek((int)fd, LIST_ENDED, SEEK_SET) < 0) return failure();

    // Each entry is replaced where it is, so this reads all of it first.
    for (char *from = to + used; count > 0; count--) {
        struct own_entry entry;
        memcpy(&entry, from, sizeof entry);
        const char *name = from + offsetof(struct own_entry, name) + entry.name.attr_dataoffset;
        uint8_t type = entry.type < sizeof types ? types[entry.type] : 0;
        used += give_entry(to + used, entry.inode, type, name, entry.name.attr_length - 1);
        from += entry.size;
    }
    return (int64_t)used;
}

// ---- Copying between files

// It is as if the kernel did it: a refusal has changed nothing, and an answer has moved both positions by that much.
CALL(copy_file_range, int64_t from, void *from_at, int64_t to, void *to_at, size_t n, int64_t flags) {
    if (flags) return -LINUX_EINVAL;
    struct stat source, target;
    int source_mode = fcntl((int)from, F_GETFL), target_mode = fcntl((int)to, F_GETFL);
    if (source_mode < 0 || target_mode < 0 || fstat((int)from, &source) || fstat((int)to, &target)) return failure();
    if (S_ISDIR(source.st_mode) || S_ISDIR(target.st_mode)) return -LINUX_EISDIR;
    if (!S_ISREG(source.st_mode) || !S_ISREG(target.st_mode)) return -LINUX_EINVAL;
    if ((source_mode & O_ACCMODE) == O_WRONLY || (target_mode & O_ACCMODE) == O_RDONLY || target_mode & O_APPEND) return -LINUX_EBADF;

    off_t read_at, write_at;
    if (from_at) memcpy(&read_at, from_at, sizeof read_at); else read_at = lseek((int)from, 0, SEEK_CUR);
    if (to_at) memcpy(&write_at, to_at, sizeof write_at); else write_at = lseek((int)to, 0, SEEK_CUR);
    if (read_at < 0 || write_at < 0) return -LINUX_EINVAL;
    if (read_at >= source.st_size) return 0;
    n = movable(n);
    if (n > (size_t)(source.st_size - read_at)) n = (size_t)(source.st_size - read_at);
    if (write_at > INT64_MAX - (off_t)n) return -linux_error(EFBIG);
    int is_same = source.st_dev == target.st_dev && source.st_ino == target.st_ino;
    if (is_same && read_at < write_at + (off_t)n && write_at < read_at + (off_t)n) return -LINUX_EINVAL;

    size_t room = n < 1 << 20 ? n : 1 << 20, copied = 0;
    char *buffer = malloc(room + 1);
    if (!buffer) return -linux_error(ENOMEM);
    int64_t error = 0;
    while (copied < n && !error) {
        ssize_t taken = pread((int)from, buffer, room < n - copied ? room : n - copied, read_at + (off_t)copied);
        if (taken < 0) error = failure();
        if (taken <= 0) break;
        for (ssize_t given = 0; given < taken;) {
            ssize_t r = pwrite((int)to, buffer + given, (size_t)(taken - given), write_at + (off_t)copied);
            if (r < 0) { error = failure(); break; }
            given += r;
            copied += (size_t)r;
        }
    }
    free(buffer);
    // What was copied counts, and the next call meets the error again.
    if (copied == 0) return error;
    read_at += (off_t)copied;
    write_at += (off_t)copied;
    if (from_at) memcpy(from_at, &read_at, sizeof read_at); else if (lseek((int)from, read_at, SEEK_SET) < 0) return failure();
    if (to_at) memcpy(to_at, &write_at, sizeof write_at); else if (lseek((int)to, write_at, SEEK_SET) < 0) return failure();
    return (int64_t)copied;
}

// ---- Time, processors and signals

CALL(clock_gettime, int64_t which, struct timespec *to) {
    clockid_t own;
    switch (which) {
    case 0: own = CLOCK_REALTIME; break;
    case 1: own = CLOCK_UPTIME_RAW; break;  // like Linux's, it stops while the machine sleeps
    case 2: own = CLOCK_PROCESS_CPUTIME_ID; break;
    case 3: own = CLOCK_THREAD_CPUTIME_ID; break;
    case 4: own = CLOCK_UPTIME_RAW; break;
    case 5: own = CLOCK_REALTIME; break;
    case 6: own = CLOCK_UPTIME_RAW_APPROX; break;
    case 7: own = CLOCK_MONOTONIC_RAW; break;
    default: return -LINUX_EINVAL;
    }
    ANSWER(clock_gettime(own, to));
}
CALL(nanosleep, const struct timespec *time, struct timespec *left) { if (!time) return -LINUX_EFAULT; ANSWER(nanosleep(time, left)); }

// A bit for each processor, which is all that its callers count.
CALL(sched_getaffinity, int64_t pid, size_t size, unsigned char *mask) {
    (void)pid;
    int count = 1;
    size_t length = sizeof count;
    sysctlbyname("hw.logicalcpu", &count, &length, NULL, 0);
    size_t used = ((size_t)count + 63) / 64 * 8;
    if (size < used) return -LINUX_EINVAL;
    memset(mask, 0, used);
    for (int i = 0; i < count; i++) mask[i / 8] |= (unsigned char)(1 << i % 8);
    return (int64_t)used;
}

// The thread that calls this keeps the signals waiting, and so do the threads that it starts later. The set has only
// signals that a program may name.
CALL(rt_sigprocmask_block, int64_t how, const void *set, int64_t old, int64_t size) {
    static const int own[][2] = {{1, SIGHUP}, {2, SIGINT}, {3, SIGQUIT}, {10, SIGUSR1}, {12, SIGUSR2}, {15, SIGTERM}, {28, SIGWINCH}};
    uint64_t rest;
    if (how != 0 || old != 0 || size != 8) return -LINUX_EINVAL;
    memcpy(&rest, set, sizeof rest);
    sigset_t blocked;
    sigemptyset(&blocked);
    for (size_t i = 0; i < sizeof own / sizeof *own; i++) {
        uint64_t bit = (uint64_t)1 << (own[i][0] - 1);
        if (rest & bit) sigaddset(&blocked, own[i][1]);
        rest &= ~bit;
    }
    if (rest) return -LINUX_EINVAL;
    int error = pthread_sigmask(SIG_BLOCK, &blocked, NULL);
    return error ? -linux_error(error) : 0;
}

// ---- Descriptors and pipes

// Linux's flags for a new descriptor. The first two are the same for a socket.
#define LINUX_O_NONBLOCK 0x800
#define LINUX_O_CLOEXEC 0x80000

// Sets what Linux's SOCK_NONBLOCK or O_NONBLOCK and their CLOEXEC ask for, or closes the descriptor.
static int64_t with_flags(int fd, int64_t flags) {
    if (fd < 0) return failure();
    int own = fcntl(fd, F_GETFL);
    int wanted = flags & LINUX_O_NONBLOCK ? own | O_NONBLOCK : own & ~O_NONBLOCK;
    if (fcntl(fd, F_SETFL, wanted) < 0 || fcntl(fd, F_SETFD, flags & LINUX_O_CLOEXEC ? FD_CLOEXEC : 0) < 0) {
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
    // Linux has one more, for a pipe that keeps each write apart. macOS doesn't.
    if (flags & ~(LINUX_O_NONBLOCK | LINUX_O_CLOEXEC)) return -LINUX_EINVAL;
    if (pipe(own)) return failure();
    int64_t r = both_with_flags(own, flags);
    if (r == 0) memcpy(fds, own, sizeof own);
    return r;
}
CALL(pipe, int *fds) { return rattle_sys_pipe2(fds, 0); }
CALL(dup, int64_t fd) { ANSWER(dup((int)fd)); }
CALL(dup2, int64_t from, int64_t to) { ANSWER(dup2((int)from, (int)to)); }
CALL(dup3, int64_t from, int64_t to, int64_t flags) {
    if (flags & ~LINUX_O_CLOEXEC || from == to) return -LINUX_EINVAL;
    int fd = dup2((int)from, (int)to);
    if (fd < 0 || (flags && fcntl(fd, F_SETFD, FD_CLOEXEC) < 0)) return failure();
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
    return (own & O_ACCMODE) | (own & O_APPEND ? 0x400 : 0) | (own & O_NONBLOCK ? 0x800 : 0) | (own & O_DSYNC ? LINUX_O_DSYNC : 0) | (own & O_SYNC ? LINUX_O_SYNC : 0);
}
CALL(ioctl_fionbio, int64_t fd, int64_t how, const int *on) { (void)how; if (!on) return -LINUX_EFAULT; int own = *on; ANSWER(ioctl((int)fd, FIONBIO, &own)); }
CALL(ioctl_fionread, int64_t fd, int64_t how, int *to) { (void)how; ANSWER(ioctl((int)fd, FIONREAD, to)); }

// Linux has one error for whatever isn't a terminal, and macOS tells the kinds apart.
static int64_t terminal_failure(void) { return errno == EBADF ? -LINUX_EBADF : -LINUX_ENOTTY; }

CALL(ioctl_tiocgwinsz, int64_t fd, int64_t how, struct winsize *to) { (void)how; return ioctl((int)fd, TIOCGWINSZ, to) ? terminal_failure() : 0; }

struct linux_termios { uint32_t input, output, control, local; uint8_t line, keys[19]; };
_Static_assert(sizeof(struct linux_termios) == 36, "as Linux has it");

static uint32_t linux_bits(tcflag_t own, const uint32_t (*pairs)[2], size_t count) {
    uint32_t bits = 0;
    for (size_t i = 0; i < count; i++) if (own & pairs[i][1]) bits |= pairs[i][0];
    return bits;
}
#define LINUX_BITS(own, ...) linux_bits(own, (const uint32_t[][2]){__VA_ARGS__}, sizeof((const uint32_t[][2]){__VA_ARGS__}) / 8)

// Linux has a code for each speed that it knows, and another for the rest.
static uint32_t linux_speed(speed_t own) {
    static const speed_t low[] = {0, 50, 75, 110, 134, 150, 200, 300, 600, 1200, 1800, 2400, 4800, 9600, 19200, 38400};
    static const speed_t high[] = {57600, 115200, 230400};
    for (uint32_t i = 0; i < sizeof low / sizeof *low; i++) if (low[i] == own) return i;
    for (uint32_t i = 0; i < sizeof high / sizeof *high; i++) if (high[i] == own) return 0x1001 + i;
    return 0x1000;
}

CALL(ioctl_tcgets, int64_t fd, int64_t how, void *to) {
    (void)how;
    // Where Linux has each key. macOS has one more, and Linux another.
    static const int keys[] = {VINTR, VQUIT, VERASE, VKILL, VEOF, VTIME, VMIN, -1, VSTART, VSTOP, VSUSP, VEOL, VREPRINT, VDISCARD, VWERASE, VLNEXT, VEOL2};
    struct termios own;
    if (tcgetattr((int)fd, &own)) return terminal_failure();
    struct linux_termios s = {
        .input = LINUX_BITS(own.c_iflag, {1, IGNBRK}, {2, BRKINT}, {4, IGNPAR}, {8, PARMRK}, {0x10, INPCK}, {0x20, ISTRIP}, {0x40, INLCR}, {0x80, IGNCR},
            {0x100, ICRNL}, {0x400, IXON}, {0x800, IXANY}, {0x1000, IXOFF}, {0x2000, IMAXBEL}, {0x4000, IUTF8}),
        .output = LINUX_BITS(own.c_oflag, {1, OPOST}, {4, ONLCR}, {8, OCRNL}, {0x10, ONOCR}, {0x20, ONLRET}, {0x40, OFILL}, {0x80, OFDEL}, {0x1800, OXTABS}),
        // Two bits have the size of a character, and the numbers go up alike.
        .control = linux_speed(cfgetospeed(&own)) | (uint32_t)(own.c_cflag & CSIZE) / CS6 * 0x10
            | LINUX_BITS(own.c_cflag, {0x40, CSTOPB}, {0x80, CREAD}, {0x100, PARENB}, {0x200, PARODD}, {0x400, HUPCL}, {0x800, CLOCAL}, {0x80000000, CRTSCTS}),
        .local = LINUX_BITS(own.c_lflag, {1, ISIG}, {2, ICANON}, {8, ECHO}, {0x10, ECHOE}, {0x20, ECHOK}, {0x40, ECHONL}, {0x80, NOFLSH}, {0x100, TOSTOP},
            {0x200, ECHOCTL}, {0x400, ECHOPRT}, {0x800, ECHOKE}, {0x1000, FLUSHO}, {0x4000, PENDIN}, {0x8000, IEXTEN}, {0x10000, EXTPROC}),
    };
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        // A key that is turned off is 0 on Linux.
        if (keys[i] >= 0 && (own.c_cc[keys[i]] != _POSIX_VDISABLE || keys[i] == VMIN || keys[i] == VTIME)) s.keys[i] = own.c_cc[keys[i]];
    }
    memcpy(to, &s, sizeof s);
    return 0;
}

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

// Linux's flags for one message that macOS has too.
static int own_message(int64_t flags) {
    static const int pairs[][2] = {{1, MSG_OOB}, {2, MSG_PEEK}, {4, MSG_DONTROUTE}, {0x40, MSG_DONTWAIT}, {0x100, MSG_WAITALL}, {0x4000, MSG_NOSIGNAL}};
    int own = 0;
    for (size_t i = 0; i < sizeof pairs / sizeof *pairs; i++) if (flags & pairs[i][0]) own |= pairs[i][1];
    return own;
}
// Most of the others are hints. These aren't, and without them a call would wait forever or give another answer. This
// gives an error, or 0.
static int64_t refuses_message(int64_t fd, int64_t flags, enum way way) {
    if (way == READS) {
        // With `MSG_TRUNC`, Linux tells how long a datagram was that didn't fit, or drops bytes of a stream. macOS can't.
        if (flags & 0x20) return -LINUX_EOPNOTSUPP;
        // Linux keeps errors apart, for whoever asks. macOS has none to give.
        return flags & 0x2000 ? -LINUX_EAGAIN : 0;
    }
    if (!(flags & 0x40)) return 0;
    // macOS knows this one for receiving, and ignores it for sending.
    int mode = fcntl((int)fd, F_GETFL);
    if (mode < 0) return failure();
    return mode & O_NONBLOCK ? 0 : -LINUX_EOPNOTSUPP;
}

CALL(socket, int64_t family, int64_t type, int64_t protocol) { return with_flags(socket(own_family(family), (int)(type & 15), (int)protocol), type); }
CALL(socketpair, int64_t family, int64_t type, int64_t protocol, int *fds) {
    int own[2];
    if (socketpair(own_family(family), (int)(type & 15), (int)protocol, own)) return failure();
    int64_t r = both_with_flags(own, type);
    if (r == 0) memcpy(fds, own, sizeof own);
    return r;
}
CALL(bind, int64_t fd, const void *address, int64_t size) { if (!address) return -LINUX_EFAULT; struct sockaddr_storage own; socklen_t n = own_address(&own, address, size); ANSWER(bind((int)fd, (struct sockaddr *)&own, n)); }
CALL(connect, int64_t fd, const void *address, int64_t size) { if (!address) return -LINUX_EFAULT; struct sockaddr_storage own; socklen_t n = own_address(&own, address, size); ANSWER(connect((int)fd, (struct sockaddr *)&own, n)); }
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
    int64_t refusal = refuses_message(fd, flags, WRITES);
    if (refusal) return refusal;
    if (!address) ANSWER(send((int)fd, from, movable(n), own_message(flags)));
    socklen_t length = own_address(&own, address, size);
    ANSWER(sendto((int)fd, from, movable(n), own_message(flags), (struct sockaddr *)&own, length));
}
// Linux takes a whole datagram even into an empty buffer, and macOS may leave it there.
static int takes_datagrams(int64_t fd) {
    int type = 0;
    socklen_t size = sizeof type;
    return getsockopt((int)fd, SOL_SOCKET, SO_TYPE, &type, &size) == 0 && type == SOCK_DGRAM;
}
static ssize_t receive(int64_t fd, void *to, size_t n, int flags, struct sockaddr *address, socklen_t *size) {
    char unused;
    if (n || !takes_datagrams(fd)) return recvfrom((int)fd, to, movable(n), flags, address, size);
    return recvfrom((int)fd, &unused, 1, flags, address, size) < 0 ? -1 : 0;
}
CALL(recvfrom, int64_t fd, void *to, size_t n, int64_t flags, void *address, uint32_t *room) {
    struct sockaddr_storage own = {0};
    socklen_t size = sizeof own;
    int64_t refusal = refuses_message(fd, flags, READS);
    if (refusal) return refusal;
    ssize_t r = receive(fd, to, n, own_message(flags), (struct sockaddr *)&own, &size);
    if (r < 0) return failure();
    if (address) give_address(&own, size, address, room);
    return r;
}
CALL(recvfrom_no_address, int64_t fd, void *to, size_t n, int64_t flags) {
    int64_t refusal = refuses_message(fd, flags, READS);
    if (refusal) return refusal;
    ANSWER(receive(fd, to, n, own_message(flags), NULL, NULL));
}

// A program's messages have no control data, which macOS lays out in its own way.
struct linux_message { void *address; uint32_t size, pad; void *list; uint64_t count; void *control; uint64_t control_size; uint32_t flags, pad2; };
_Static_assert(sizeof(struct linux_message) == 56, "as on x86-64");

// Reads a message's buffers into `own`, of which there are `MOST_BUFFERS`, and gives how many bytes they have or an error.
static int64_t message_buffers(const struct linux_message *message, struct iovec *own) {
    if (message->control || message->control_size) return -LINUX_EINVAL;
    if (message->count > MOST_BUFFERS) return -LINUX_EMSGSIZE;
    ssize_t total = copy_buffers(own, message->list, message->count);
    return total < 0 ? -LINUX_EINVAL : total;
}
CALL(sendmsg, int64_t fd, const void *header, int64_t flags) {
    struct linux_message message;
    struct iovec list[MOST_BUFFERS];
    struct sockaddr_storage address;
    memcpy(&message, header, sizeof message);
    int64_t total = message_buffers(&message, list);
    if (total < 0) return total;
    int64_t refusal = refuses_message(fd, flags, WRITES);
    if (refusal) return refusal;
    struct msghdr own = {.msg_iov = list, .msg_iovlen = message.count ? (int)message.count : 1};
    if (message.address) own.msg_name = &address, own.msg_namelen = own_address(&address, message.address, message.size);
    ANSWER(sendmsg((int)fd, &own, own_message(flags)));
}
CALL(recvmsg, int64_t fd, void *header, int64_t flags) {
    struct linux_message message;
    struct iovec list[MOST_BUFFERS];
    struct sockaddr_storage address = {0};
    char unused;
    memcpy(&message, header, sizeof message);
    int64_t total = message_buffers(&message, list);
    if (total < 0) return total;
    int64_t refusal = refuses_message(fd, flags, READS);
    if (refusal) return refusal;
    struct msghdr own = {.msg_name = &address, .msg_namelen = sizeof address, .msg_iov = list, .msg_iovlen = message.count ? (int)message.count : 1};
    // As in `receive`, an empty buffer still takes a datagram.
    int takes_all = total == 0 && takes_datagrams(fd);
    if (takes_all) list[0] = (struct iovec){&unused, 1}, own.msg_iovlen = 1;
    ssize_t r = recvmsg((int)fd, &own, own_message(flags));
    if (r < 0) return failure();
    int is_cut = own.msg_flags & MSG_TRUNC || (takes_all && r > 0);
    if (message.address) give_address(&address, own.msg_namelen, message.address, &message.size);
    message.control_size = 0;
    message.flags = (own.msg_flags & MSG_OOB ? 1u : 0) | (own.msg_flags & MSG_CTRUNC ? 8u : 0) | (is_cut ? 0x20u : 0) | (own.msg_flags & MSG_EOR ? 0x80u : 0);
    memcpy(header, &message, sizeof message);
    return takes_all ? 0 : r;
}

CALL(poll, struct pollfd *all, int64_t count, int64_t milliseconds) {
    // The first eight events have the same bits. Linux's others mean something else on macOS, or nothing. For `POLLPRI`,
    // macOS doesn't tell of a socket's urgent byte, so a program would wait forever.
    for (int64_t i = 0; i < count; i++) if (all[i].events & (~0xff | POLLPRI)) return -LINUX_EINVAL;
    // Linux waits forever for any negative time, and macOS only for -1.
    ANSWER(poll(all, (nfds_t)count, (int)milliseconds < 0 ? -1 : (int)milliseconds));
}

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
    if (own_level < 0) return -LINUX_ENOPROTOOPT;
    if (!from) return -LINUX_EFAULT;
    // Linux takes an `int` for these two, and macOS a byte. -1 is the usual count of hops.
    if (own_level == IPPROTO_IP && (own == IP_MULTICAST_TTL || own == IP_MULTICAST_LOOP) && size == 4) {
        int value;
        memcpy(&value, from, sizeof value);
        if (own == IP_MULTICAST_LOOP) value = value != 0;
        else if (value == -1) value = 1;
        if (value < 0 || value > 255) return -LINUX_EINVAL;
        unsigned char byte = (unsigned char)value;
        ANSWER(setsockopt((int)fd, own_level, own, &byte, 1));
    }
    ANSWER(setsockopt((int)fd, own_level, own, from, (socklen_t)size));
}
static int64_t get_option(int64_t fd, int64_t level, int64_t name, void *to, uint32_t *room) {
    int own, own_level = own_option(level, name, &own);
    if (own_level < 0) return -LINUX_ENOPROTOOPT;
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
