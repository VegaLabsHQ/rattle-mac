// Tests of the calls on files.

#include "test.h"

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

// Linux's flags for `openat`. The standard library gives the first two each time.
#define USUAL 0x80100
#define WRONLY 1
#define RDWR 2
#define CREAT 0x40
#define EXCL 0x80
#define TRUNC 0x200
#define APPEND 0x400

static int64_t open_file(const char *path, int64_t flags) { return rattle_sys_openat(HERE, AT(path), USUAL | flags, flags & CREAT ? 0640 : 0); }
static int exists(const char *path) { struct stat s; return lstat(path, &s) == 0; }

TEST(opening) {
    IS(open_file("a", RDWR), -2 /* ENOENT */);
    int64_t fd = open_file("a", RDWR | CREAT | EXCL);
    HOLDS(fd >= 0);
    IS(rattle_sys_fcntl_getfl(fd, 3), 2);
    IS(rattle_sys_fcntl_getfd(fd, 1), 1);
    IS(open_file("a", RDWR | CREAT | EXCL), -17 /* EEXIST */);
    IS(rattle_sys_write(fd, AT("abc"), 3), 3);
    int64_t end = open_file("a", WRONLY | APPEND);
    IS(rattle_sys_fcntl_getfl(end, 3), 0x401);
    IS(rattle_sys_write(end, AT("de"), 2), 2);
    IS(rattle_sys_lseek(end, 0, 1), 5);

    // `O_DSYNC`, and `O_SYNC`, which has one more bit. The one for large files changes nothing.
    IS(rattle_sys_fcntl_getfl(open_file("a", RDWR | 0x1000), 3), 0x1002);
    IS(rattle_sys_fcntl_getfl(open_file("a", RDWR | 0x101000), 3), 0x101002);
    IS(rattle_sys_fcntl_getfl(open_file("a", 0x8000 | 0x800), 3), 0x800);
    IS(fcntl((int)open_file("a", WRONLY | 0x1000), F_GETFL) & (O_SYNC | O_DSYNC), O_DSYNC);
    HOLDS(fcntl((int)open_file("a", WRONLY | 0x101000), F_GETFL) & O_SYNC);

    // What macOS can't do: `O_ASYNC`, `O_DIRECT`, `O_NOATIME`, `O_PATH`, a file with no name, and bits that Linux doesn't have.
    static const int64_t others[] = {0x2000, 0x4000, 0x40000, 0x200000, 0x410000, 0x400000, 0x100000, 0x800000, 0x80000000};
    for (size_t i = 0; i < sizeof others / sizeof *others; i++) IS(open_file("a", others[i]), -22 /* EINVAL */);
    IS(open_file("a", WRONLY | CREAT | TRUNC | 0x200000), -22 /* EINVAL */);
    IS(rattle_sys_lseek(fd, 0, 2), 5);

    IS(rattle_sys_symlink(AT("a"), AT("link")), 0);
    IS(open_file("link", 0x20000 /* O_NOFOLLOW */), -40 /* ELOOP */);
    IS(open_file("a", 0x10000 /* O_DIRECTORY */), -20 /* ENOTDIR */);
    HOLDS(open_file(".", 0x10000) >= 0);
    IS(rattle_sys_close(open_file("a", WRONLY | TRUNC)), 0);
    IS(rattle_sys_lseek(fd, 0, 2), 0);
    HOLDS(rattle_sys_open(AT("a"), USUAL, 0) >= 0);
}

TEST(saving) {
    int64_t fd = make_file("a", "abc"), folder = open_file(".", 0x10000);
    int ends[2];
    IS(rattle_sys_fsync(fd), 0);
    IS(count_full_saves(), 1);
    IS(rattle_sys_fdatasync(fd), 0);
    IS(count_full_saves(), 2);
    IS(rattle_sys_fsync(folder), 0);
    IS(rattle_sys_pipe2(AT(ends), 0), 0);
    IS(rattle_sys_fsync(ends[1]), -22 /* EINVAL */);
    IS(rattle_sys_fsync(99), -9 /* EBADF */);

    // A file system that can't do more has done what it can. After any other error, the bytes aren't safe.
    static const int less[] = {ENOTSUP, ENOTTY, EINVAL, ENODEV, ENOSYS};
    for (size_t i = 0; i < sizeof less / sizeof *less; i++) { fail_fcntl(F_FULLFSYNC, less[i]); IS(rattle_sys_fsync(fd), 0); }
    fail_fcntl(F_FULLFSYNC, EIO);
    IS(rattle_sys_fsync(fd), -5 /* EIO */);
    IS(rattle_sys_fdatasync(fd), -5 /* EIO */);
    fail_fcntl(F_FULLFSYNC, ENOSPC);
    IS(rattle_sys_fsync(fd), -28 /* ENOSPC */);
}

TEST(times) {
    int64_t fd = make_file("a", "abc");
    struct { int64_t seconds, nanoseconds; } two[] = {{1000, 5000}, {2000, 0}};
    struct stat s;
    // As `File::set_times` does it: an empty path, and the descriptor itself.
    IS(rattle_sys_utimensat(fd, AT(""), AT(two), 0x1000), 0);
    IS(stat("a", &s), 0);
    HOLDS(s.st_atimespec.tv_sec == 1000 && s.st_atimespec.tv_nsec == 5000 && s.st_mtimespec.tv_sec == 2000);
    IS(rattle_sys_utimensat(fd, AT(""), AT(two), 0), -2 /* ENOENT */);
    // `UTIME_OMIT` and `UTIME_NOW`.
    two[0].nanoseconds = 0x3ffffffe;
    two[1].nanoseconds = 0x3fffffff;
    time_t before = time(NULL);
    IS(rattle_sys_utimensat(HERE, AT("a"), AT(two), 0), 0);
    IS(stat("a", &s), 0);
    HOLDS(s.st_atimespec.tv_sec == 1000 && s.st_mtimespec.tv_sec >= before);
    // A link, and what it leads to.
    IS(rattle_sys_symlink(AT("a"), AT("link")), 0);
    two[0].seconds = 77;
    two[0].nanoseconds = 0;
    IS(rattle_sys_utimensat(HERE, AT("link"), AT(two), 0x100), 0);
    IS(stat("a", &s), 0);
    IS(s.st_atimespec.tv_sec, 1000);
    IS(lstat("link", &s), 0);
    IS(s.st_atimespec.tv_sec, 77);
    // The current directory, with no path.
    IS(rattle_sys_utimensat(HERE, AT(""), AT(two), 0x1000), 0);
    IS(stat(".", &s), 0);
    IS(s.st_atimespec.tv_sec, 77);
}

TEST(removing) {
    make_file("a", "");
    make_file("b", "");
    IS(rattle_sys_mkdir(AT("folder"), 0755), 0);
    IS(rattle_sys_symlink(AT("folder"), AT("link")), 0);
    IS(rattle_sys_unlink(AT("folder")), -21 /* EISDIR */);
    IS(rattle_sys_unlinkat(HERE, AT("folder"), 0), -21 /* EISDIR */);
    IS(rattle_sys_unlinkat(HERE, AT("a"), 0x200), -20 /* ENOTDIR */);
    IS(rattle_sys_unlink(AT("link")), 0);
    IS(rattle_sys_unlink(AT("a")), 0);
    IS(rattle_sys_unlink(AT("a")), -2 /* ENOENT */);
    IS(rattle_sys_unlinkat(HERE, AT("b"), 1), -22 /* EINVAL */);
    IS(rattle_sys_unlinkat(HERE, AT("b"), 0), 0);
    IS(rattle_sys_unlinkat(HERE, AT("folder"), 0x200), 0);
    HOLDS(!exists("a") && !exists("b") && !exists("folder") && !exists("link"));
}

TEST(renaming) {
    struct stat a, b, s;
    make_file("a", "");
    make_file("b", "");
    IS(stat("a", &a), 0);
    IS(stat("b", &b), 0);
    // `RENAME_NOREPLACE` and `RENAME_EXCHANGE`. Two at once mean nothing, and macOS doesn't have `RENAME_WHITEOUT`.
    IS(rattle_sys_renameat2(HERE, AT("a"), HERE, AT("b"), 1), -17 /* EEXIST */);
    IS(rattle_sys_renameat2(HERE, AT("a"), HERE, AT("b"), 3), -22 /* EINVAL */);
    IS(rattle_sys_renameat2(HERE, AT("a"), HERE, AT("b"), 4), -22 /* EINVAL */);
    IS(stat("a", &s), 0);
    IS(s.st_ino, a.st_ino);
    IS(rattle_sys_renameat2(HERE, AT("a"), HERE, AT("b"), 2), 0);
    IS(stat("a", &s), 0);
    IS(s.st_ino, b.st_ino);
    IS(rattle_sys_renameat2(HERE, AT("a"), HERE, AT("c"), 1), 0);
    IS(rattle_sys_renameat2(HERE, AT("c"), HERE, AT("b"), 0), 0);
    IS(stat("b", &s), 0);
    HOLDS(s.st_ino == b.st_ino && !exists("a") && !exists("c"));

    // A link to a link, or to what it leads to.
    IS(rattle_sys_symlink(AT("b"), AT("link")), 0);
    IS(rattle_sys_linkat(HERE, AT("link"), HERE, AT("d"), 0), 0);
    IS(lstat("d", &s), 0);
    HOLDS(S_ISLNK(s.st_mode));
    IS(rattle_sys_linkat(HERE, AT("link"), HERE, AT("e"), 0x400), 0);
    IS(lstat("e", &s), 0);
    IS(s.st_ino, b.st_ino);
    // `AT_EMPTY_PATH`
    IS(rattle_sys_linkat(HERE, AT("b"), HERE, AT("f"), 0x1000), -22 /* EINVAL */);
}

TEST(seeking) {
    int64_t fd = make_file("a", "abc");
    // `SEEK_DATA` and `SEEK_HOLE`. A file ends with a hole.
    IS(rattle_sys_lseek(fd, 1, 3), 1);
    IS(rattle_sys_lseek(fd, 1, 4), 3);
    IS(rattle_sys_lseek(fd, 3, 3), -6 /* ENXIO */);
    IS(rattle_sys_lseek(fd, 1, 0), 1);
    IS(rattle_sys_lseek(fd, 1, 1), 2);
    IS(rattle_sys_lseek(fd, -1, 2), 2);
    IS(rattle_sys_lseek(fd, 0, 5), -22 /* EINVAL */);
}

// Where Linux's `stat` on x86-64 has each field, and its `statx` on any computer.
TEST(file_facts) {
    uint64_t old[19], *new;
    uint32_t facts[65];
    struct stat own;
    int64_t fd = make_file("a", "");
    struct { int64_t seconds, nanoseconds; } two[] = {{1000, 5000}, {2000, 7000}};
    IS(ftruncate((int)fd, 100000), 0);
    IS(rattle_sys_pwrite64(fd, AT("abc"), 3, 50000), 3);
    IS(link("a", "b"), 0);
    IS(chmod("a", 0640), 0);
    IS(rattle_sys_utimensat(HERE, AT("a"), AT(two), 0), 0);
    IS(stat("a", &own), 0);
    HOLDS(own.st_nlink == 2 && own.st_size == 100000 && own.st_uid != own.st_gid && own.st_blocks > 0 && own.st_ctimespec.tv_sec > 2000);
    old[18] = 77;
    facts[64] = 77;
    for (int i = 0; i < 4; i++) {
        memset(old, 0xff, 144);
        IS(i == 0 ? rattle_sys_stat(AT("b"), AT(old)) : i == 1 ? rattle_sys_lstat(AT("b"), AT(old)) : i == 2 ? rattle_sys_fstat(fd, AT(old)) : rattle_sys_newfstatat(fd, AT(""), AT(old), 0x1000), 0);
        HOLDS(old[1] == own.st_ino && old[2] == 2 && old[6] == 100000 && old[7] == (uint64_t)own.st_blksize && old[8] == (uint64_t)own.st_blocks);
        IS((uint32_t)old[3], 0100640);
        IS(old[3] >> 32, own.st_uid);
        IS(old[4], own.st_gid);
        HOLDS(old[9] == 1000 && old[10] == 5000 && old[11] == 2000 && old[12] == 7000);
        HOLDS(old[13] == (uint64_t)own.st_ctimespec.tv_sec && old[14] == (uint64_t)own.st_ctimespec.tv_nsec);
        IS(old[18], 77);
    }
    for (int i = 0; i < 2; i++) {
        memset(facts, 0xff, 256);
        IS(i == 0 ? rattle_sys_statx(HERE, AT("b"), 0, 0xfff, AT(facts)) : rattle_sys_statx(fd, AT(""), 0x1000, 0xfff, AT(facts)), 0);
        new = (uint64_t *)facts;
        IS(facts[0] & 0xfff, 0xfff);
        HOLDS(facts[1] == (uint32_t)own.st_blksize && facts[4] == 2 && facts[5] == own.st_uid && facts[6] == own.st_gid);
        IS((uint16_t)facts[7], 0100640);
        HOLDS(new[4] == own.st_ino && new[5] == 100000 && new[6] == (uint64_t)own.st_blocks);
        // The times of reading, making, changing and writing, each with its nanoseconds in 32 bits.
        HOLDS(new[8] == 1000 && facts[18] == 5000 && new[14] == 2000 && facts[30] == 7000);
        HOLDS(new[10] == (uint64_t)own.st_birthtimespec.tv_sec && facts[22] == (uint32_t)own.st_birthtimespec.tv_nsec);
        HOLDS(new[12] == (uint64_t)own.st_ctimespec.tv_sec && facts[26] == (uint32_t)own.st_ctimespec.tv_nsec);
        IS(facts[64], 77);
    }
    IS(rattle_sys_symlink(AT("a"), AT("link")), 0);
    IS(rattle_sys_lstat(AT("link"), AT(old)), 0);
    IS((uint32_t)old[3] >> 12, 012);
    IS(rattle_sys_newfstatat(HERE, AT("link"), AT(old), 0x100), 0);
    IS((uint32_t)old[3] >> 12, 012);
    IS(rattle_sys_newfstatat(HERE, AT("link"), AT(old), 0), 0);
    IS(old[1], own.st_ino);
    IS(rattle_sys_stat(AT("missing"), AT(old)), -2 /* ENOENT */);
    IS(rattle_sys_fstat(99, AT(old)), -9 /* EBADF */);
}

// How Linux puts a device's two numbers together.
static uint64_t device(uint64_t kind, uint64_t unit) { return (kind & 0xfffff000) << 32 | (kind & 0xfff) << 8 | (unit & 0xffffff00) << 12 | (unit & 0xff); }

TEST(devices) {
    // A `stat` and a `statx` of Linux, as words.
    uint64_t old[18];
    uint32_t new[64];
    struct stat own;
    static const char *const paths[] = {"/dev/null", ".", "/dev/disk0"};
    for (int i = 0; i < 3; i++) {
        IS(stat(paths[i], &own), 0);
        IS(rattle_sys_stat(AT(paths[i]), AT(old)), 0);
        IS(rattle_sys_statx(HERE, AT(paths[i]), 0, 0xfff, AT(new)), 0);
        IS(old[0], device(major(own.st_dev), minor(own.st_dev)));
        IS(old[5], device(major(own.st_rdev), minor(own.st_rdev)));
        // `stx_rdev` is at 128, and `stx_dev` at 136.
        IS(device(new[32], new[33]), old[5]);
        IS(device(new[34], new[35]), old[0]);
        IS(old[1], own.st_ino);
        IS(((uint32_t *)old)[6], own.st_mode);
    }
    IS(old[5] >> 8 & 0xfff, major(own.st_rdev));
}

TEST(owners) {
    int64_t fd = make_file("a", ""), nobody = 0xffffffff;
    struct stat s;
    IS(rattle_sys_symlink(AT("missing"), AT("link")), 0);
    IS(rattle_sys_chown(AT("a"), nobody, nobody), 0);
    IS(rattle_sys_chown(AT("a"), getuid(), getgid()), 0);
    IS(rattle_sys_fchown(fd, nobody, getgid()), 0);
    IS(stat("a", &s), 0);
    HOLDS(s.st_uid == getuid() && s.st_gid == getgid());
    // Only one of the two follows a link.
    IS(rattle_sys_chown(AT("link"), nobody, nobody), -2 /* ENOENT */);
    IS(rattle_sys_lchown(AT("link"), nobody, nobody), 0);
    IS(rattle_sys_lchown(AT("missing"), nobody, nobody), -2 /* ENOENT */);
    IS(rattle_sys_fchown(99, nobody, nobody), -9 /* EBADF */);
    if (getuid()) {
        IS(rattle_sys_chown(AT("a"), 0, nobody), -1 /* EPERM */);
        IS(rattle_sys_fchown(fd, 0, nobody), -1 /* EPERM */);
        IS(rattle_sys_lchown(AT("link"), 0, nobody), -1 /* EPERM */);
    }
}

#define LARGE 3000001
static char large[LARGE], copy[LARGE];

TEST(copying) {
    int64_t from = make_file("from", ""), to = make_file("to", ""), offset;
    // Places come from byte buffers, at any address.
    char places[17], *from_at = places + 1, *to_at = places + 9;
    for (int i = 0; i < LARGE; i++) large[i] = (char)(i * 7 + i / 1000);
    IS(rattle_sys_write(from, AT(large), LARGE), LARGE);
    IS(rattle_sys_lseek(from, 1, 0), 1);
    // As `fs::copy` calls it, up to the end. Both files' positions move.
    IS(rattle_sys_copy_file_range(from, 0, to, 0, 1 << 30, 0), LARGE - 1);
    IS(rattle_sys_lseek(from, 0, 1), LARGE);
    IS(rattle_sys_lseek(to, 0, 1), LARGE - 1);
    IS(rattle_sys_copy_file_range(from, 0, to, 0, 1 << 30, 0), 0);
    IS(rattle_sys_pread64(to, AT(copy), LARGE, 0), LARGE - 1);
    IS(memcmp(copy, large + 1, LARGE - 1), 0);

    // With places, the files' own positions stay.
    offset = 10;
    memcpy(from_at, &offset, 8);
    offset = 4000000;
    memcpy(to_at, &offset, 8);
    IS(rattle_sys_copy_file_range(from, AT(from_at), to, AT(to_at), 100, 0), 100);
    memcpy(&offset, from_at, 8);
    IS(offset, 110);
    memcpy(&offset, to_at, 8);
    IS(offset, 4000100);
    IS(rattle_sys_lseek(from, 0, 1), LARGE);
    IS(rattle_sys_lseek(to, 0, 1), LARGE - 1);
    IS(rattle_sys_pread64(to, AT(copy), 200, 4000000), 100);
    IS(memcmp(copy, large + 10, 100), 0);

    // Inside one file, but not onto itself.
    offset = 0;
    memcpy(from_at, &offset, 8);
    offset = 50;
    memcpy(to_at, &offset, 8);
    IS(rattle_sys_copy_file_range(from, AT(from_at), from, AT(to_at), 51, 0), -22 /* EINVAL */);
    IS(rattle_sys_copy_file_range(from, AT(from_at), from, AT(to_at), 50, 0), 50);
    IS(rattle_sys_copy_file_range(from, AT(to_at), from, AT(from_at), 0, 0), 0);
    // The other way around, up to the byte where it began.
    offset = 50;
    memcpy(from_at, &offset, 8);
    offset = 0;
    memcpy(to_at, &offset, 8);
    IS(rattle_sys_copy_file_range(from, AT(from_at), from, AT(to_at), 51, 0), -22 /* EINVAL */);
    IS(rattle_sys_copy_file_range(from, AT(from_at), from, AT(to_at), 50, 0), 50);
    // There is no place after the last one.
    offset = INT64_MAX - 10;
    memcpy(to_at, &offset, 8);
    IS(rattle_sys_copy_file_range(from, AT(from_at), to, AT(to_at), 11, 0), -27 /* EFBIG */);
    // Only the bytes that are there count, so this one doesn't reach itself.
    offset = LARGE - 10;
    memcpy(from_at, &offset, 8);
    offset = 0;
    memcpy(to_at, &offset, 8);
    IS(rattle_sys_copy_file_range(from, AT(from_at), from, AT(to_at), LARGE, 0), 10);
    IS(rattle_sys_pread64(from, AT(copy), 11, 0), 11);
    HOLDS(!memcmp(copy, large + LARGE - 10, 10) && copy[10] == large[10]);
    offset = -1;
    memcpy(from_at, &offset, 8);
    IS(rattle_sys_copy_file_range(from, AT(from_at), to, 0, 1, 0), -22 /* EINVAL */);

    int ends[2];
    int64_t folder = open_file(".", 0);
    IS(rattle_sys_pipe2(AT(ends), 0), 0);
    IS(rattle_sys_lseek(from, 0, 0), 0);
    IS(rattle_sys_copy_file_range(from, 0, to, 0, 1, 1), -22 /* EINVAL */);
    IS(rattle_sys_copy_file_range(folder, 0, to, 0, 1, 0), -21 /* EISDIR */);
    IS(rattle_sys_copy_file_range(from, 0, folder, 0, 1, 0), -21 /* EISDIR */);
    IS(rattle_sys_copy_file_range(ends[0], 0, to, 0, 1, 0), -22 /* EINVAL */);
    IS(rattle_sys_copy_file_range(from, 0, ends[1], 0, 1, 0), -22 /* EINVAL */);
    IS(rattle_sys_copy_file_range(99, 0, to, 0, 1, 0), -9 /* EBADF */);
    IS(rattle_sys_copy_file_range(from, 0, 99, 0, 1, 0), -9 /* EBADF */);
    IS(rattle_sys_copy_file_range(from, 0, open_file("to", 0), 0, 1, 0), -9 /* EBADF */);
    IS(rattle_sys_copy_file_range(from, 0, open_file("to", WRONLY | APPEND), 0, 1, 0), -9 /* EBADF */);
    // Even at the end, where there is nothing to read.
    offset = open_file("from", WRONLY);
    IS(rattle_sys_lseek(offset, 0, 2), LARGE);
    IS(rattle_sys_copy_file_range(offset, 0, to, 0, 1, 0), -9 /* EBADF */);
    IS(rattle_sys_lseek(from, 0, 1), 0);
}

TEST(own_path) {
    char path[4096] = {0}, start[8] = {0};
    const char *own = ((char **)rattle_input_bounds[3])[0];
    int64_t length = rattle_sys_readlink(AT("/proc/self/exe"), AT(path), sizeof path);
    HOLDS(length > 0 && path[0] == '/');
    IS(strlen(path), length);
    struct stat a, b;
    IS(stat(path, &a), 0);
    IS(stat(own, &b), 0);
    IS(a.st_ino, b.st_ino);
    // Linux cuts what doesn't fit, and gives no zero after it.
    IS(rattle_sys_readlink(AT("/proc/self/exe"), AT(start), 5), 5);
    IS(memcmp(start, path, 5), 0);
    IS(start[5], 0);
    IS(rattle_sys_symlink(AT("target"), AT("link")), 0);
    IS(rattle_sys_readlink(AT("link"), AT(path), sizeof path), 6);
    IS(rattle_sys_readlink(AT("missing"), AT(path), sizeof path), -2 /* ENOENT */);
}

// macOS's number for the current directory is one that Linux has no meaning for.
TEST(foreign_directories) {
    make_file("a", "");
    IS(rattle_sys_unlinkat(0xfffffffe, AT("a"), 0), -9 /* EBADF */);
    IS(rattle_sys_openat(0xfffffffe, AT("a"), USUAL, 0), -9 /* EBADF */);
    HOLDS(exists("a"));
    IS(rattle_sys_unlinkat(0xffffff9c, AT("a"), 0), 0);
}

TEST(numbers) {
    int64_t two[2], start[2], random[2] = {0};
    IS(rattle_sys_umask(07777) & ~0777, 0);
    IS(rattle_sys_umask(022), 0777);
    for (int which = 0; which < 8; which++) { two[0] = -1; IS(rattle_sys_clock_gettime(which, AT(two)), 0); HOLDS(two[0] >= 0 && two[1] < 1000000000); }
    IS(rattle_sys_clock_gettime(8, AT(two)), -22 /* EINVAL */);
    // The coarse clocks tell the same times as the others.
    IS(rattle_sys_clock_gettime(0, AT(start)), 0);
    IS(rattle_sys_clock_gettime(5, AT(two)), 0);
    HOLDS(two[0] - start[0] <= 1 && start[0] - two[0] <= 1);
    IS(rattle_sys_clock_gettime(1, AT(start)), 0);
    IS(rattle_sys_clock_gettime(6, AT(two)), 0);
    HOLDS(two[0] - start[0] <= 1 && start[0] - two[0] <= 1);
    IS(rattle_sys_nanosleep(0, 0), -14 /* EFAULT */);
    IS(rattle_sys_getrandom(AT(random), 16, 0), 16);
    HOLDS(random[0] && random[1]);
    IS(rattle_sys_getrandom(AT(random), 16, 8), -22 /* EINVAL */);
    IS(rattle_sys_getrandom(AT(random), 16, 6), -22 /* EINVAL */);
}

// ---- Signals

static _Atomic uint32_t is_blocked;
static void look_at_mask(void *p) {
    (void)p;
    sigset_t own;
    pthread_sigmask(SIG_BLOCK, NULL, &own);
    is_blocked = sigismember(&own, SIGUSR1) ? 1 : 2;
    rattle_wake((uint32_t *)&is_blocked, 1);
}
TEST(signals) {
    // HUP, INT, QUIT, USR1, USR2, TERM and WINCH, by Linux's numbers. Two of them have others on macOS.
    uint64_t all = 0x8004a07, one = 1 << 9, bad = 1 << 16 | 2;
    sigset_t own;
    IS(rattle_sys_rt_sigprocmask_block(0, AT(&bad), 0, 8), -22 /* EINVAL */);
    pthread_sigmask(SIG_BLOCK, NULL, &own);
    for (int i = 1; i < 32; i++) IS(sigismember(&own, i), 0);
    IS(rattle_sys_rt_sigprocmask_block(0, AT(&one), 0, 8), 0);
    // It would end the process, and waits instead.
    IS(kill(getpid(), SIGUSR1), 0);
    IS(sigpending(&own), 0);
    IS(sigismember(&own, SIGUSR1), 1);
    IS(rattle_sys_rt_sigprocmask_block(0, AT(&all), 0, 8), 0);
    pthread_sigmask(SIG_BLOCK, NULL, &own);
    for (int i = 1; i < 32; i++) IS(sigismember(&own, i), i == SIGHUP || i == SIGINT || i == SIGQUIT || i == SIGUSR1 || i == SIGUSR2 || i == SIGTERM || i == SIGWINCH);
    // A new thread has its parent's.
    IS(rattle_spawn(look_at_mask, NULL, 0), 1);
    while (!is_blocked) rattle_wait((uint32_t *)&is_blocked, 0, 0, 0);
    IS(is_blocked, 1);
}

TEST(pipes) {
    int ends[2];
    char byte;
    IS(rattle_sys_pipe2(AT(ends), 0x80800), 0);
    IS(rattle_sys_fcntl_getfd(ends[0], 1), 1);
    IS(rattle_sys_fcntl_getfl(ends[1], 3), 0x801);
    IS(rattle_sys_read(ends[0], AT(&byte), 1), -11 /* EAGAIN */);
    // Linux's `O_DIRECT` keeps each write apart.
    IS(rattle_sys_pipe2(AT(ends), 0x4000), -22 /* EINVAL */);
    IS(rattle_sys_dup3(ends[0], 50, 0x80000), 50);
    IS(rattle_sys_fcntl_getfd(50, 1), 1);
    IS(rattle_sys_dup3(ends[0], 51, 0x800), -22 /* EINVAL */);
    IS(rattle_sys_dup3(ends[0], ends[0], 0), -22 /* EINVAL */);
    IS(rattle_sys_fcntl_getfd(51, 1), -9 /* EBADF */);
    IS(rattle_sys_ioctl_fionbio(ends[0], 0x5421, 0), -14 /* EFAULT */);
    int on = 0;
    IS(rattle_sys_ioctl_fionbio(ends[0], 0x5421, AT(&on)), 0);
    IS(rattle_sys_fcntl_getfl(ends[0], 3), 0);
    on = 1;
    IS(rattle_sys_ioctl_fionbio(ends[0], 0x5421, AT(&on)), 0);
    IS(rattle_sys_fcntl_getfl(ends[0], 3), 0x800);
}
