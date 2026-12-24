// Tests of transfers that are larger than what one call moves: 0x7ffff000 bytes on Linux, and less than 2 GiB on macOS.

#include "test.h"

#include <string.h>
#include <sys/mman.h>

#define MOST 0x7ffff000
#define SIZE ((int64_t)5 << 29)

struct buffer { char *start; int64_t size; };

#if __has_feature(thread_sanitizer)
// ThreadSanitizer would keep 5 GB of notes on this buffer, and only one thread touches it.
void AnnotateIgnoreReadsBegin(const char *, int);
void AnnotateIgnoreWritesBegin(const char *, int);
#define ONE_THREAD() (AnnotateIgnoreReadsBegin(__FILE__, __LINE__), AnnotateIgnoreWritesBegin(__FILE__, __LINE__))
#else
#define ONE_THREAD() (void)0
#endif

// It takes twice the memory even to look at the notes on a word, so these two leave it out.
#define UNWATCHED __attribute__((no_sanitize("thread")))

// Every word of the file says where it is.
UNWATCHED static void fill(uint64_t *words) { for (int64_t i = 0; i < SIZE / 8; i++) words[i] = (uint64_t)i * 0x9e3779b97f4a7c15; }
UNWATCHED static void check(const uint64_t *words, int64_t from, int64_t to) {
    for (int64_t i = from / 8; i < to / 8; i++) if (words[i] != (uint64_t)i * 0x9e3779b97f4a7c15) fail(__FILE__, __LINE__, "a word of the large file, at", i * 8, 0);
}

TEST(large_file) {
    ONE_THREAD();
    uint64_t *words = rattle_map_pages((uint64_t)SIZE);
    int64_t start = AT(words);
    fill(words);
    int64_t fd = make_file("large", "");
    IS(rattle_sys_write(fd, start, SIZE), MOST);
    IS(rattle_sys_write(fd, start + MOST, SIZE - MOST), SIZE - MOST);

    memset(words, 0xff, (size_t)SIZE);
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    IS(rattle_sys_read(fd, start, SIZE), MOST);
    check(words, 0, MOST);
    HOLDS(words[MOST / 8] == UINT64_MAX);
    IS(rattle_sys_read(fd, start + MOST, SIZE), SIZE - MOST);
    check(words, 0, SIZE);
    IS(rattle_sys_read(fd, start, SIZE), 0);

    // The other ways to read, with a list whose second buffer is cut.
    struct buffer list[] = {{(char *)words, SIZE / 2}, {(char *)words + SIZE / 2, SIZE / 2}};
    memset(words, 0xff, (size_t)SIZE);
    IS(rattle_sys_pread64(fd, start, SIZE, 0), MOST);
    check(words, 0, MOST);
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    IS(rattle_sys_readv(fd, AT(list), 2), MOST);
    IS(rattle_sys_lseek(fd, 0, 1), MOST);
    IS(rattle_sys_preadv(fd, AT(list), 2, 0), MOST);
    check(words, 0, MOST);
    HOLDS(words[MOST / 8] == UINT64_MAX);
    // The list is the program's, and stays as it was.
    HOLDS(list[1].size == SIZE / 2);

    int64_t copy = make_file("copy", "");
    IS(rattle_sys_lseek(fd, 0, 0), 0);
    IS(rattle_sys_copy_file_range(fd, 0, copy, 0, SIZE, 0), MOST);
    IS(rattle_sys_copy_file_range(fd, 0, copy, 0, SIZE, 0), SIZE - MOST);
    memset(words, 0xff, (size_t)SIZE);
    IS(rattle_sys_pread64(copy, start, SIZE, 0), MOST);
    IS(rattle_sys_pread64(copy, start + MOST, SIZE, MOST), SIZE - MOST);
    check(words, 0, SIZE);
    IS(rattle_sys_close(copy), 0);
    IS(rattle_sys_close(fd), 0);
}

TEST(large_transfers) {
    ONE_THREAD();
    int64_t start = AT(rattle_map_pages((uint64_t)SIZE)), null = rattle_sys_openat(HERE, AT("/dev/null"), 0x80102 /* O_RDWR, O_NOCTTY, O_CLOEXEC */, 0);
    struct buffer list[] = {{(char *)start, SIZE / 2}, {(char *)start, SIZE / 2}, {(char *)start, SIZE / 2}};
    HOLDS(null >= 0);
    IS(rattle_sys_write(null, start, SIZE), MOST);
    IS(rattle_sys_pwrite64(null, start, SIZE, 0), MOST);
    IS(rattle_sys_writev(null, AT(list), 3), MOST);
    IS(rattle_sys_pwritev(null, AT(list), 3, 0), MOST);
    IS(rattle_sys_pwritev2(null, AT(list), 3, -1, 0, 1), MOST);
    // Linux refuses a buffer whose size is negative as a signed number.
    list[2].size = -1;
    IS(rattle_sys_writev(null, AT(list), 3), -22 /* EINVAL */);
}

TEST(large_sends) {
    ONE_THREAD();
    int ends[2];
    int64_t start = AT(rattle_map_pages((uint64_t)SIZE)), address = 0;
    IS(rattle_sys_socketpair(1, 0x801 /* SOCK_STREAM, SOCK_NONBLOCK */, 0, AT(ends)), 0);
    int64_t sent = rattle_sys_sendto(ends[0], start, SIZE, 0x4000 /* MSG_NOSIGNAL */, 0, 0);
    HOLDS(sent > 0);
    IS(rattle_sys_recvfrom_no_address(ends[1], start, SIZE, 0, 0), sent);
    struct buffer list[] = {{(char *)start, SIZE}, {(char *)start, SIZE}};
    struct { int64_t address, address_size; struct buffer *list; int64_t count, control, control_size, flags; } message = {.address = address, .list = list, .count = 2};
    // A datagram can't be cut, so this one is too large on both.
    struct { uint16_t family; uint8_t port[2], ip[4], zero[8]; } to = {.family = 2, .port = {0, 9}, .ip = {127, 0, 0, 1}};
    IS(rattle_sys_sendto(rattle_sys_socket(2, 2 /* SOCK_DGRAM */, 0), start, SIZE, 0, AT(&to), sizeof to), -90 /* EMSGSIZE */);
    sent = rattle_sys_sendmsg(ends[1], AT(&message), 0);
    HOLDS(sent > 0);
    IS(rattle_sys_recvmsg(ends[0], AT(&message), 0), sent);
}
