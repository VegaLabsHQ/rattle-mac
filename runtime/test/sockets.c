// Tests of the calls on sockets.

#include "test.h"

#include <poll.h>
#include <signal.h>
#include <string.h>
#include <unistd.h>

#define STREAM 1
#define DATAGRAM 2
#define NONBLOCK 0x800

struct buffer { const void *start; int64_t size; };
// Linux's `msghdr` on x86-64.
struct message { void *address; uint32_t address_size, pad; struct buffer *list; uint64_t count; void *control; uint64_t control_size; uint32_t flags, pad2; };
_Static_assert(sizeof(struct message) == 56, "as Linux has it");
// Linux's `sockaddr_in`: a family of two bytes, and then a port and an address, whose first byte is the highest.
struct address { uint16_t family; uint8_t port[2], ip[4], zero[8]; };

static int64_t make_receiver(struct address *own) {
    uint32_t size = sizeof *own;
    int64_t fd = rattle_sys_socket(2, DATAGRAM, 0);
    *own = (struct address){.family = 2, .ip = {127, 0, 0, 1}};
    HOLDS(fd >= 0);
    IS(rattle_sys_bind(fd, AT(own), sizeof *own), 0);
    IS(rattle_sys_getsockname(fd, AT(own), AT(&size)), 0);
    HOLDS(size == 16 && own->family == 2 && own->ip[0] == 127 && (own->port[0] || own->port[1]));
    return fd;
}

TEST(messages) {
    struct address a, b, from;
    int64_t to_a = make_receiver(&a), to_b = make_receiver(&b);
    char one[4] = {0}, two[8] = {0};
    // The header may be at any address, as each buffer may.
    char room[sizeof(struct message) + 1];
    struct buffer out[] = {{"ab", 2}, {"", 0}, {"cdef", 4}}, in[] = {{one, 3}, {two, 8}};
    struct message sent = {.address = &a, .address_size = sizeof a, .list = out, .count = 3};
    struct message got = {.address = &from, .address_size = sizeof from, .list = in, .count = 2, .flags = 0xffffffff};
    memcpy(room + 1, &sent, sizeof sent);
    IS(rattle_sys_sendmsg(to_b, AT(room + 1), 0), 6);
    memcpy(room + 1, &got, sizeof got);
    IS(rattle_sys_recvmsg(to_a, AT(room + 1), 0), 6);
    memcpy(&got, room + 1, sizeof got);
    IS(memcmp(one, "abc", 4), 0);
    IS(memcmp(two, "def\0", 5), 0);
    IS(memcmp(&from, &b, sizeof b), 0);
    HOLDS(got.address == &from && got.address_size == 16 && got.list == in && got.count == 2 && got.control_size == 0 && got.flags == 0);

    // A datagram that doesn't fit loses its end, and the flags tell.
    in[0].size = 2;
    IS(rattle_sys_sendto(to_b, AT("12345"), 5, 0, AT(&a), sizeof a), 5);
    got = (struct message){.list = in, .count = 1};
    IS(rattle_sys_recvmsg(to_a, AT(&got), 0), 2);
    IS(got.flags, 0x20 /* MSG_TRUNC */);
    IS(got.address_size, 0);

    // No buffers still take a whole datagram, and an empty one arrives.
    IS(rattle_sys_sendto(to_b, AT("12345"), 5, 0, AT(&a), sizeof a), 5);
    got = (struct message){.list = in, .count = 0};
    IS(rattle_sys_recvmsg(to_a, AT(&got), 0), 0);
    IS(got.flags, 0x20 /* MSG_TRUNC */);
    IS(rattle_sys_sendto(to_b, AT("12345"), 5, 0, AT(&a), sizeof a), 5);
    IS(rattle_sys_recvfrom_no_address(to_a, AT(one), 0, 0, 0), 0);
    sent.count = 0;
    IS(rattle_sys_sendmsg(to_b, AT(&sent), 0), 0);
    got = (struct message){.list = in, .count = 1};
    IS(rattle_sys_recvmsg(to_a, AT(&got), 0), 0);
    IS(got.flags, 0);
    IS(rattle_sys_recvfrom_no_address(to_a, AT(one), 1, 0x40, 0), -11 /* EAGAIN */);

    // What the runtime doesn't do is an error, and nothing is sent.
    static struct buffer many[1025];
    char control[32] = {0};
    sent = (struct message){.address = &a, .address_size = sizeof a, .list = out, .count = 3, .control = control, .control_size = sizeof control};
    IS(rattle_sys_sendmsg(to_b, AT(&sent), 0), -22 /* EINVAL */);
    got = (struct message){.list = in, .count = 1, .control = control, .control_size = sizeof control};
    IS(rattle_sys_recvmsg(to_a, AT(&got), 0x40), -22 /* EINVAL */);
    sent = (struct message){.address = &a, .address_size = sizeof a, .list = many, .count = 1025};
    IS(rattle_sys_sendmsg(to_b, AT(&sent), 0), -90 /* EMSGSIZE */);
    out[2].size = -1;
    sent = (struct message){.address = &a, .address_size = sizeof a, .list = out, .count = 3};
    IS(rattle_sys_sendmsg(to_b, AT(&sent), 0), -22 /* EINVAL */);
    IS(rattle_sys_recvfrom_no_address(to_a, AT(one), 1, 0x40, 0), -11 /* EAGAIN */);
    IS(rattle_sys_bind(to_a, 0, 16), -14 /* EFAULT */);
    IS(rattle_sys_connect(to_a, 0, 16), -14 /* EFAULT */);
}

// The same, with the address of whoever sent it.
static void receive_addresses(void) {
    struct { struct address address; char after[4]; } from;
    struct address a, b;
    uint32_t size = sizeof from;
    char bytes[8] = {0};
    int64_t to_a = make_receiver(&a), to_b = make_receiver(&b);
    IS(rattle_sys_sendto(to_b, AT("hi"), 2, 0, AT(&a), sizeof a), 2);
    memset(&from, 'x', sizeof from);
    // `MSG_PEEK`, and then for good.
    IS(rattle_sys_recvfrom(to_a, AT(bytes), 8, 2, AT(&from), AT(&size)), 2);
    size = sizeof from;
    memset(&from, 'x', sizeof from);
    IS(rattle_sys_recvfrom(to_a, AT(bytes), 8, 0, AT(&from), AT(&size)), 2);
    HOLDS(size == 16 && !memcmp(&from.address, &b, sizeof b) && !memcmp(from.after, "xxxx", 4) && !memcmp(bytes, "hi", 3));
    // If there is less room, the size still tells the whole.
    IS(rattle_sys_sendto(to_b, AT("hi"), 2, 0, AT(&a), sizeof a), 2);
    size = 4;
    memset(&from, 'x', sizeof from);
    IS(rattle_sys_recvfrom(to_a, AT(bytes), 8, 0, AT(&from), AT(&size)), 2);
    HOLDS(size == 16 && !memcmp(&from, &b, 4) && !memcmp((char *)&from + 4, "xxxx", 4));
    IS(rattle_sys_recvfrom(to_a, AT(bytes), 8, 0x40, AT(&from), AT(&size)), -11 /* EAGAIN */);
    IS(rattle_sys_recvfrom(to_a, AT(bytes), 8, 0x2000, AT(&from), AT(&size)), -11 /* EAGAIN */);
    IS(rattle_sys_recvfrom(to_a, AT(bytes), 8, 0x20, AT(&from), AT(&size)), -95 /* EOPNOTSUPP */);
    // `MSG_DONTROUTE`, to an address that no network has: only a gateway could take it.
    struct address far = {.family = 2, .port = {0, 9}, .ip = {203, 0, 113, 1}};
    IS(rattle_sys_sendto(to_b, AT("hi"), 2, 4, AT(&far), sizeof far), -101 /* ENETUNREACH */);
}

TEST(message_ends) {
    receive_addresses();
    int ends[2];
    char byte;
    struct buffer in[] = {{&byte, 1}};
    struct message got = {.list = in, .count = 1};
    IS(rattle_sys_socketpair(1, STREAM, 0, AT(ends)), 0);
    IS(rattle_sys_close(ends[1]), 0);
    IS(rattle_sys_recvmsg(ends[0], AT(&got), 0), 0);
    // A stream with an empty buffer has nothing to wait for.
    IS(rattle_sys_socketpair(1, STREAM, 0, AT(ends)), 0);
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(&byte), 0, 0, 0), 0);
    IS(rattle_sys_recvmsg(99, AT(&got), 0), -9 /* EBADF */);
    IS(rattle_sys_sendmsg(99, AT(&got), 0), -9 /* EBADF */);
    int64_t file = make_file("a", "");
    IS(rattle_sys_recvmsg(file, AT(&got), 0), -88 /* ENOTSOCK */);
    IS(rattle_sys_sendmsg(file, AT(&got), 0), -88 /* ENOTSOCK */);
}

// A header with one buffer.
static int64_t receive_one(int64_t fd, char *to, int64_t size, int64_t flags) {
    struct buffer in[] = {{to, size}};
    struct message got = {.list = in, .count = 1};
    return rattle_sys_recvmsg(fd, AT(&got), flags);
}
static int64_t send_one(int64_t fd, const char *from, int64_t size, int64_t flags) {
    struct buffer out[] = {{from, size}};
    struct message sent = {.list = out, .count = 1};
    return rattle_sys_sendmsg(fd, AT(&sent), flags);
}
static int64_t late_end;
static void write_late(void *p) { (void)p; usleep(100000); IS(rattle_sys_write(late_end, AT("x"), 1), 1); }

TEST(message_flags) {
    int ends[2], fast[2];
    char bytes[8] = {0};
    IS(rattle_sys_socketpair(1, STREAM, 0, AT(ends)), 0);
    IS(receive_one(ends[0], bytes, 8, 0x40), -11 /* EAGAIN */);
    IS(receive_one(ends[0], bytes, 8, 0x2000), -11 /* EAGAIN */);
    IS(receive_one(ends[0], bytes, 8, 0x20), -95 /* EOPNOTSUPP */);
    IS(send_one(ends[1], "abc", 3, 0x40), -95 /* EOPNOTSUPP */);
    // `MSG_EOR` is a hint for a stream, and macOS has an error for it.
    IS(send_one(ends[1], "ab", 2, 0x80), 2);
    IS(receive_one(ends[0], bytes, 8, 2), 2);
    IS(receive_one(ends[0], bytes, 8, 0), 2);
    // `MSG_WAITALL` waits for the rest.
    late_end = ends[1];
    for (int i = 0; i < 2; i++) {
        IS(rattle_sys_write(ends[1], AT("abc"), 3), 3);
        IS(rattle_spawn(write_late, NULL, 0), 1);
        IS(i ? receive_one(ends[0], bytes, 4, 0x100) : rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 4, 0x100, 0), 4);
        IS(memcmp(bytes, "abcx", 4), 0);
    }
    memset(bytes, 0, sizeof bytes);
    IS(rattle_sys_socketpair(1, STREAM, 0, AT(ends)), 0);
    // `MSG_DONTWAIT` for receiving, and a look that takes nothing.
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 8, 0x40, 0), -11 /* EAGAIN */);
    IS(rattle_sys_sendto(ends[1], AT("abc"), 3, 0x4000, 0, 0), 3);
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 8, 2, 0), 3);
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 2, 0x40, 0), 2);
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 8, 0x40, 0), 1);
    IS(memcmp(bytes, "cbc", 3), 0);
    // Linux keeps errors apart, and there are none.
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 8, 0x2000, 0), -11 /* EAGAIN */);

    // macOS would wait for room in spite of `MSG_DONTWAIT`, unless the socket itself never waits.
    IS(rattle_sys_sendto(ends[1], AT("abc"), 3, 0x40, 0, 0), -95 /* EOPNOTSUPP */);
    IS(rattle_sys_recvfrom_no_address(ends[0], AT(bytes), 8, 0x40, 0), -11 /* EAGAIN */);
    IS(rattle_sys_sendto(99, AT("abc"), 3, 0x40, 0, 0), -9 /* EBADF */);
    IS(rattle_sys_socketpair(1, STREAM | NONBLOCK, 0, AT(fast)), 0);
    static char block[65536];
    int64_t sent;
    int count = 0;
    while ((sent = rattle_sys_sendto(fast[0], AT(block), sizeof block, 0x40, 0, 0)) > 0) count++;
    IS(sent, -11 /* EAGAIN */);
    HOLDS(count > 0);

    // `MSG_NOSIGNAL`, with SIGPIPE as it is in a new process.
    signal(SIGPIPE, SIG_DFL);
    IS(rattle_sys_close(ends[0]), 0);
    IS(rattle_sys_sendto(ends[1], AT("abc"), 3, 0x4000, 0, 0), -32 /* EPIPE */);
}

TEST(accepting) {
    struct address own = {.family = 2, .ip = {127, 0, 0, 1}}, peer;
    uint32_t size = sizeof own;
    char byte = 0;
    int64_t door = rattle_sys_socket(2, STREAM | NONBLOCK, 0), caller = rattle_sys_socket(2, STREAM, 0);
    IS(rattle_sys_bind(door, AT(&own), sizeof own), 0);
    IS(rattle_sys_listen(door, 1), 0);
    IS(rattle_sys_getsockname(door, AT(&own), AT(&size)), 0);
    IS(rattle_sys_accept(door, 0, 0), -11 /* EAGAIN */);
    IS(rattle_sys_connect(caller, AT(&own), sizeof own), 0);
    struct pollfd wait = {.fd = (int)door, .events = 1};
    IS(rattle_sys_poll(AT(&wait), 1, -1), 1);
    size = sizeof peer;
    int64_t inner = rattle_sys_accept(door, AT(&peer), AT(&size));
    HOLDS(inner >= 0 && size == 16);
    // Linux's doesn't take over that `door` never waits.
    IS(rattle_sys_fcntl_getfl(door, 3), 0x802);
    IS(rattle_sys_fcntl_getfl(inner, 3), 2);
    IS(rattle_sys_getsockname(caller, AT(&own), AT(&size)), 0);
    IS(memcmp(&own, &peer, sizeof own), 0);

    // `MSG_OOB`: the byte is apart from the others.
    IS(rattle_sys_sendto(caller, AT("ab"), 2, 1, 0, 0), 2);
    IS(rattle_sys_recvfrom_no_address(inner, AT(&byte), 1, 0, 0), 1);
    IS(byte, 'a');
    IS(rattle_sys_recvfrom_no_address(inner, AT(&byte), 1, 0x40, 0), -11 /* EAGAIN */);
    IS(rattle_sys_recvfrom_no_address(inner, AT(&byte), 1, 1, 0), 1);
    IS(byte, 'b');
    IS(rattle_sys_recvfrom_no_address(inner, AT(&byte), 1, 0x40, 0), -11 /* EAGAIN */);
}

TEST(polling) {
    int ends[2];
    char byte;
    IS(rattle_sys_pipe2(AT(ends), 0), 0);
    late_end = ends[1];
    struct pollfd two[] = {{.fd = ends[0], .events = 1}, {.fd = 99, .events = 1}};
    IS(rattle_sys_poll(AT(two), 1, 0), 0);
    IS(rattle_sys_poll(AT(two), 2, 0), 1);
    HOLDS(two[0].revents == 0 && two[1].revents == 0x20 /* POLLNVAL */);
    // Any negative time waits for as long as it takes.
    static const int64_t times[] = {-1, -5, INT32_MIN};
    for (int i = 0; i < 3; i++) {
        IS(rattle_spawn(write_late, NULL, 0), 1);
        IS(rattle_sys_poll(AT(two), 1, times[i]), 1);
        IS(two[0].revents, 1);
        IS(rattle_sys_read(ends[0], AT(&byte), 1), 1);
    }
    // `POLLRDHUP`, which macOS doesn't have, isn't left out in silence.
    two[0].events = 0x2001;
    IS(rattle_sys_poll(AT(two), 1, 0), -22 /* EINVAL */);
    // Nor is `POLLPRI`, which macOS has and doesn't report.
    two[0].events = 3;
    IS(rattle_sys_poll(AT(two), 1, 0), -22 /* EINVAL */);
    // Linux's `POLLWRNORM` is another event on macOS, and `POLLWRBAND` none.
    two[0].events = 0x100;
    IS(rattle_sys_poll(AT(two), 1, 0), -22 /* EINVAL */);
    two[0].events = 0x200;
    IS(rattle_sys_poll(AT(two), 1, 0), -22 /* EINVAL */);
}

typedef int64_t option_call(int64_t, int64_t, int64_t, int64_t, int64_t);
static int64_t options_fd;
static int64_t set(option_call call, int64_t name, int value) { return call(options_fd, 0, name, AT(&value), 4); }
static int get(option_call call, int64_t name) {
    int value = 77;
    uint32_t size = 4;
    IS(call(options_fd, 0, name, AT(&value), AT(&size)), 0);
    IS(size, 4);
    return value;
}
#define TTL 33
#define LOOP 34

TEST(socket_options) {
    options_fd = rattle_sys_socket(2, DATAGRAM, 0);
    IS(set(rattle_sys_setsockopt_ip_multicast_ttl, TTL, 42), 0);
    IS(get(rattle_sys_getsockopt_ip_multicast_ttl, TTL), 42);
    IS(set(rattle_sys_setsockopt_ip_multicast_ttl, TTL, 255), 0);
    IS(get(rattle_sys_getsockopt_ip_multicast_ttl, TTL), 255);
    IS(set(rattle_sys_setsockopt_ip_multicast_ttl, TTL, 256), -22 /* EINVAL */);
    IS(set(rattle_sys_setsockopt_ip_multicast_ttl, TTL, -2), -22 /* EINVAL */);
    IS(get(rattle_sys_getsockopt_ip_multicast_ttl, TTL), 255);
    IS(set(rattle_sys_setsockopt_ip_multicast_ttl, TTL, -1), 0);
    IS(get(rattle_sys_getsockopt_ip_multicast_ttl, TTL), 1);
    IS(set(rattle_sys_setsockopt_ip_multicast_loop, LOOP, 0), 0);
    IS(get(rattle_sys_getsockopt_ip_multicast_loop, LOOP), 0);
    IS(set(rattle_sys_setsockopt_ip_multicast_loop, LOOP, 256), 0);
    IS(get(rattle_sys_getsockopt_ip_multicast_loop, LOOP), 1);
    IS(rattle_sys_setsockopt_ip_multicast_loop(options_fd, 0, LOOP, 0, 4), -14 /* EFAULT */);
}
