// Tests of the calls that take a list of buffers.

#include "test.h"

#include <errno.h>
#include <fcntl.h>
#include <string.h>

struct buffer { const void *start; int64_t size; };

// A list may be at any address.
static char room[2000 * sizeof(struct buffer) + 1];
static int64_t give_list(const struct buffer *list, size_t count) { memcpy(room + 1, list, count * sizeof *list); return AT(room + 1); }

TEST(buffer_lists) {
    int64_t fd = make_file("a", "");
    char a[4] = {0}, b[8] = {0};
    const struct buffer out[] = {{"abc", 3}, {NULL, 0}, {"defgh", 5}}, in[] = {{a, 3}, {b, 8}};
    IS(rattle_sys_writev(fd, give_list(out, 3), 3), 8);
    IS(rattle_sys_lseek(fd, 0, 1), 8);
    IS(rattle_sys_pwritev(fd, give_list(out, 3), 3, 6), 8);
    IS(rattle_sys_lseek(fd, 0, 1), 8);
    IS(rattle_sys_preadv(fd, give_list(in, 2), 2, 1), 11);
    IS(memcmp(a, "bcd", 4), 0);
    IS(memcmp(b, "efabcdef", 8), 0);
    IS(rattle_sys_readv(fd, give_list(in, 2), 2), 6);
    IS(memcmp(a, "cde", 3), 0);
    IS(memcmp(b, "fghbcdef", 8), 0);
    IS(rattle_sys_readv(fd, give_list(in, 2), 2), 0);
    IS(rattle_sys_preadv(fd, give_list(in, 2), 2, -1), -22 /* EINVAL */);
    IS(rattle_sys_pwritev(fd, give_list(out, 3), 3, -1), -22 /* EINVAL */);
    IS(rattle_sys_readv(99, give_list(in, 2), 2), -9 /* EBADF */);

    // Linux takes 1,024 at once.
    static struct buffer many[1025];
    static char bytes[1025], back[1025];
    for (int i = 0; i < 1025; i++) { bytes[i] = (char)i; many[i] = (struct buffer){&bytes[i], 1}; }
    fd = make_file("b", "");
    IS(rattle_sys_writev(fd, give_list(many, 1025), 1025), -22 /* EINVAL */);
    IS(rattle_sys_writev(fd, give_list(many, 1024), 1024), 1024);
    for (int i = 0; i < 1025; i++) many[i].start = &back[i];
    IS(rattle_sys_preadv(fd, give_list(many, 1025), 1025, 0), -22 /* EINVAL */);
    IS(rattle_sys_preadv(fd, give_list(many, 1024), 1024, 0), 1024);
    IS(memcmp(bytes, back, 1024), 0);
}

// macOS refuses a list with nothing in it. Linux answers 0, once it has looked at the descriptor.
TEST(empty_lists) {
    make_file("a", "abc");
    int64_t in = rattle_sys_openat(HERE, AT("a"), 0, 0), out = rattle_sys_openat(HERE, AT("a"), 1, 0);
    const struct buffer none[] = {{NULL, 0}, {"a", 0}};
    for (int64_t count = 0; count < 3; count++) {
        IS(rattle_sys_readv(in, give_list(none, 2), count), 0);
        IS(rattle_sys_preadv(in, give_list(none, 2), count, 0), 0);
        IS(rattle_sys_writev(out, give_list(none, 2), count), 0);
        IS(rattle_sys_pwritev(out, give_list(none, 2), count, 0), 0);
        IS(rattle_sys_preadv(in, give_list(none, 2), count, -1), -22 /* EINVAL */);
        IS(rattle_sys_readv(out, give_list(none, 2), count), -9 /* EBADF */);
        IS(rattle_sys_writev(in, give_list(none, 2), count), -9 /* EBADF */);
        IS(rattle_sys_writev(99, give_list(none, 2), count), -9 /* EBADF */);
    }
    // It neither waits for a datagram nor takes one.
    int ends[2];
    char byte = 0;
    IS(rattle_sys_socketpair(1, 2 /* SOCK_DGRAM */, 0, AT(ends)), 0);
    IS(rattle_sys_readv(ends[0], give_list(none, 2), 1), 0);
    IS(rattle_sys_write(ends[1], AT("x"), 1), 1);
    IS(rattle_sys_readv(ends[0], give_list(none, 2), 1), 0);
    IS(rattle_sys_read(ends[0], AT(&byte), 1), 1);
    IS(byte, 'x');
}

TEST(list_options) {
    int64_t fd = make_file("a", "");
    char back[8] = {0};
    const struct buffer out[] = {{"abc", 3}}, in[] = {{back, 8}};
    // An offset of -1 is the file's own position, which then moves.
    IS(rattle_sys_pwritev2(fd, give_list(out, 1), 1, -1, 0, 0), 3);
    IS(rattle_sys_lseek(fd, 0, 1), 3);
    IS(rattle_sys_pwritev2(fd, give_list(out, 1), 1, 3, 0, 0), 3);
    IS(rattle_sys_lseek(fd, 0, 1), 3);
    IS(rattle_sys_preadv2(fd, give_list(in, 1), 1, -1, 0, 0), 3);
    IS(rattle_sys_lseek(fd, 0, 1), 6);
    IS(rattle_sys_preadv2(fd, give_list(in, 1), 1, 1, 0, 1 /* RWF_HIPRI */), 5);
    IS(memcmp(back, "bcabc", 5), 0);
    IS(rattle_sys_preadv2(fd, give_list(in, 1), 1, -2, 0, 0), -22 /* EINVAL */);

    // `RWF_DSYNC` and `RWF_SYNC` save what they wrote, and nothing else does.
    IS(count_full_saves(), 0);
    IS(rattle_sys_pwritev2(fd, give_list(out, 1), 1, 0, 0, 2), 3);
    IS(count_full_saves(), 1);
    IS(rattle_sys_pwritev2(fd, give_list(out, 1), 1, 0, 0, 4), 3);
    IS(count_full_saves(), 2);
    fail_fcntl(F_FULLFSYNC, EIO);
    IS(rattle_sys_pwritev2(fd, give_list(out, 1), 1, 0, 0, 2), -5 /* EIO */);
    fail_fcntl(0, 0);

    // `RWF_NOWAIT`, `RWF_APPEND`, `RWF_NOAPPEND`, `RWF_ATOMIC`, `RWF_DONTCACHE`, and one that no Linux has. Nothing is written.
    static const int64_t others[] = {8, 0x10, 0x20, 0x40, 0x80, 0x40000000};
    for (size_t i = 0; i < sizeof others / sizeof *others; i++) {
        IS(rattle_sys_pwritev2(fd, give_list(out, 1), 1, 6, 0, others[i]), -95 /* EOPNOTSUPP */);
        IS(rattle_sys_preadv2(fd, give_list(in, 1), 1, 0, 0, others[i]), -95 /* EOPNOTSUPP */);
    }
    IS(rattle_sys_lseek(fd, 0, 2), 6);
}
