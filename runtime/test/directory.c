// Tests of listing a directory.

#include "test.h"

#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#define COUNT 1200

// What a listing has to give: each name once, with its kind and its file's number.
static struct { char name[256]; uint8_t kind; uint64_t inode; int seen; } wanted[COUNT + 10];
static int count;

static void expect(const char *name, uint8_t kind) {
    struct stat s;
    IS(lstat(name, &s), 0);
    strcpy(wanted[count].name, name);
    wanted[count].kind = kind;
    wanted[count++].inode = s.st_ino;
}
static int64_t open_folder(const char *path) { return rattle_sys_openat(HERE, AT(path), 0x90100 /* O_DIRECTORY, O_CLOEXEC, O_NOCTTY */, 0); }

// Takes a `linux_dirent64` apart: a number, a place, a size of 2 bytes, a kind and a name.
static int read_entries(const char *from, int64_t size) {
    int entries = 0;
    for (int64_t at = 0; at < size; entries++) {
        uint64_t inode;
        int64_t place;
        uint16_t length;
        memcpy(&inode, from + at, 8);
        memcpy(&place, from + at + 8, 8);
        memcpy(&length, from + at + 16, 2);
        const char *name = from + at + 19;
        HOLDS(length % 8 == 0 && length >= 24 && at + length <= size);
        HOLDS(strlen(name) + 20 <= length && strlen(name) + 28 > length);
        for (size_t i = strlen(name); i < length - 19u; i++) IS(name[i], 0);
        // A place that `lseek` doesn't take.
        IS(place, -1);
        int found = 0;
        for (int i = 0; i < count; i++) if (!strcmp(wanted[i].name, name)) { found = 1; wanted[i].seen++; IS((uint8_t)from[at + 18], wanted[i].kind); IS(inode, wanted[i].inode); }
        if (!found) fail(__FILE__, __LINE__, "the listing gave a name that isn't there, after", entries, 0);
        at += length;
    }
    return entries;
}
static void list_all(int64_t fd, size_t size) {
    char *buffer = malloc(size);
    int64_t n;
    for (int i = 0; i < count; i++) wanted[i].seen = 0;
    while ((n = rattle_sys_getdents64(fd, AT(buffer), (int64_t)size)) > 0) read_entries(buffer, n);
    IS(n, 0);
    // The end stays the end.
    IS(rattle_sys_getdents64(fd, AT(buffer), (int64_t)size), 0);
    for (int i = 0; i < count; i++) if (wanted[i].seen != 1) { fputs(wanted[i].name, stderr); fail(__FILE__, __LINE__, " was given this often", wanted[i].seen, 1); }
    free(buffer);
}

TEST(listing) {
    IS(mkdir("folder", 0755), 0);
    IS(chdir("folder"), 0);
    // Names of every length, and one that isn't ASCII.
    for (int i = 0; i < COUNT; i++) {
        char name[256];
        int length = snprintf(name, sizeof name, "%d", i);
        for (; length < i % 256; length++) name[length] = 'x';
        name[length] = 0;
        close((int)make_file(name, ""));
        expect(name, 8);
    }
    close((int)make_file("\xea\xb0\x80\xf0\x9f\x8e\xae", ""));
    expect("\xea\xb0\x80\xf0\x9f\x8e\xae", 8);
    IS(mkdir("inner", 0755), 0);
    expect("inner", 4);
    IS(symlink("missing", "link"), 0);
    expect("link", 10);
    IS(mkfifo("fifo", 0644), 0);
    expect("fifo", 1);
    struct sockaddr_un address = {.sun_family = AF_UNIX, .sun_path = "socket"};
    IS(bind(socket(AF_UNIX, SOCK_STREAM, 0), (struct sockaddr *)&address, sizeof address), 0);
    expect("socket", 12);
    expect(".", 4);
    expect("..", 4);

    int64_t fd = open_folder(".");
    list_all(fd, 4096);
    // From the start again, and with other sizes.
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    list_all(fd, 1 << 20);
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    list_all(fd, 400);
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    list_all(fd, (size_t)16 << 20);
}

TEST(listing_nothing) {
    char buffer[4096];
    IS(mkdir("folder", 0755), 0);
    IS(chdir("folder"), 0);
    expect(".", 4);
    expect("..", 4);
    int64_t fd = open_folder(".");
    list_all(fd, 4096);
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    list_all(fd, 4096);
    // Devices are kinds of their own.
    count = 0;
    IS(chdir("/dev"), 0);
    int64_t n = rattle_sys_getdents64(open_folder("."), AT(buffer), 4096);
    int found = 0;
    for (int64_t at = 0; at < n; at += *(uint16_t *)(buffer + at + 16)) if (!strcmp(buffer + at + 19, "null")) { found = 1; IS(buffer[at + 18], 2); }
    HOLDS(found);
}

TEST(listing_errors) {
    char buffer[4096];
    int ends[2];
    memset(buffer, 'x', sizeof buffer);
    make_file("a-name-that-needs-some-room", "");
    IS(rattle_sys_getdents64(make_file("a", ""), AT(buffer), 4096), -20 /* ENOTDIR */);
    IS(rattle_sys_pipe2(AT(ends), 0), 0);
    IS(rattle_sys_getdents64(ends[0], AT(buffer), 4096), -20 /* ENOTDIR */);
    IS(rattle_sys_getdents64(99, AT(buffer), 4096), -9 /* EBADF */);
    int64_t fd = open_folder(".");
    // Too small for the first entries. Nothing is lost by that.
    IS(rattle_sys_getdents64(fd, AT(buffer), 24), -22 /* EINVAL */);
    IS(rattle_sys_getdents64(fd, AT(buffer), 47), -22 /* EINVAL */);
    for (int i = 0; i < 4096; i++) IS(buffer[i], 'x');
    // The next one has room for two entries, and not for the rest.
    IS(rattle_sys_getdents64(fd, AT(buffer), 60), -22 /* EINVAL */);
    for (int i = 60; i < 4096; i++) IS(buffer[i], 'x');
    expect(".", 4);
    expect("..", 4);
    expect("a", 8);
    expect("a-name-that-needs-some-room", 8);
    list_all(fd, 4096);
    // One that was removed while it was open.
    IS(mkdir("gone", 0755), 0);
    fd = open_folder("gone");
    IS(rmdir("gone"), 0);
    while (rattle_sys_getdents64(fd, AT(buffer), 4096) > 0) {}
}
