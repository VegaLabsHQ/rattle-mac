// What the tests of the runtime share. They call it as compiled programs do: a system call takes an i64 for each argument.
// The numbers that they expect are Linux's, written here by hand from its headers, and never taken from the runtime.

#pragma once

#include "../runtime.h"

#include <stdint.h>
#include <stdio.h>

_Noreturn void fail(const char *file, int line, const char *what, int64_t got, int64_t wanted);

// Ends the test unless the two are the same.
#define IS(got, wanted) do { int64_t g = (int64_t)(got), w = (int64_t)(wanted); if (g != w) fail(__FILE__, __LINE__, #got, g, w); } while (0)
#define HOLDS(x) IS(!!(x), 1)

#define AT(p) ((int64_t)(p))
// Linux's number for the current directory.
#define HERE ((int64_t)-100)

#if __has_feature(thread_sanitizer) || __has_feature(address_sanitizer)
#define IS_SANITIZED 1
#else
#define IS_SANITIZED 0
#endif

// Makes a file with this text, and gives its descriptor, for reading and writing.
int64_t make_file(const char *path, const char *text);

// Has the runtime's next `fcntl` with this command fail with an error of macOS's, until this is called with 0.
void fail_fcntl(int command, int error);
// How often the runtime has asked the drive to save.
int count_full_saves(void);

struct memory { uint64_t used, mapped; };
struct memory measure_memory(void);

// Runs `body` on this many threads, and waits for them all.
void run_threads(int count, void (*body)(int index));

#define TEST(name) void test_##name(void)
// Every test, with how it ends: an exit code, or a signal.
#define ALL_TESTS(X) \
    X(first_thread) X(inputs) X(exit_code) X(deep_stack) X(stack_overflow) X(thread_stack_overflow) X(large_frame_overflow) X(panic) X(blocked_panic) X(heap_overflow) X(blocked_heap_overflow) X(large_type) X(many_tables) X(wild_pointer) X(broken_pipe) \
    X(spawning) X(million_threads) X(waiting) X(long_wait) X(ten_million_wakes) X(waking_some) \
    X(unmapping_part) X(unmapping_in_any_order) X(mapping_sizes) X(mapping_again) X(unmapping_side_by_side) X(refused_mappings) \
    X(large_file) X(large_transfers) X(large_sends) \
    X(opening) X(saving) X(times) X(removing) X(renaming) X(seeking) X(file_facts) X(devices) X(owners) X(copying) X(own_path) X(foreign_directories) X(numbers) \
    X(listing) X(listing_nothing) X(listing_errors) \
    X(buffer_lists) X(empty_lists) X(list_options) \
    X(messages) X(message_ends) X(message_flags) X(accepting) X(polling) X(socket_options) \
    X(terminals) X(signals) X(pipes) X(errors) \
    X(enter) X(enter_ends) X(enter_exit) X(enter_fault_stacks) X(enter_exit_on_stack) X(enter_early) X(enter_stack) X(enter_blocked_stack)
#define DECLARE(name) TEST(name);
ALL_TESTS(DECLARE)

#define CALL1(name) int64_t rattle_sys_##name(int64_t);
#define CALL2(name) int64_t rattle_sys_##name(int64_t, int64_t);
#define CALL3(name) int64_t rattle_sys_##name(int64_t, int64_t, int64_t);
#define CALL4(name) int64_t rattle_sys_##name(int64_t, int64_t, int64_t, int64_t);
#define CALL5(name) int64_t rattle_sys_##name(int64_t, int64_t, int64_t, int64_t, int64_t);
#define CALL6(name) int64_t rattle_sys_##name(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t);
int64_t rattle_sys_getpid(void);
int64_t rattle_sys_gettid(void);
CALL1(close) CALL1(fsync) CALL1(fdatasync) CALL1(rmdir) CALL1(unlink) CALL1(umask) CALL1(exit_group)
CALL2(fstat) CALL2(stat) CALL2(lstat) CALL2(fcntl_getfd) CALL2(fcntl_getfl) CALL2(mkdir) CALL2(symlink) CALL2(pipe2) CALL2(listen) CALL2(shutdown)
CALL2(nanosleep) CALL2(clock_gettime)
CALL3(read) CALL3(write) CALL3(readv) CALL3(writev) CALL3(lseek) CALL3(chown) CALL3(fchown) CALL3(lchown) CALL3(getdents64) CALL3(readlink) CALL3(open)
CALL3(unlinkat) CALL3(sendmsg) CALL3(recvmsg) CALL3(ioctl_tcgets) CALL3(ioctl_tiocgwinsz) CALL3(ioctl_fionbio) CALL3(poll) CALL3(getrandom) CALL3(dup3) CALL3(bind) CALL3(connect)
CALL3(getsockname) CALL3(socket) CALL3(accept)
CALL4(openat) CALL4(pread64) CALL4(pwrite64) CALL4(preadv) CALL4(pwritev) CALL4(utimensat) CALL4(rt_sigprocmask_block) CALL4(socketpair) CALL4(newfstatat)
CALL5(statx) CALL5(renameat2) CALL5(linkat) CALL5(recvfrom_no_address) CALL5(setsockopt_ip_multicast_ttl) CALL5(setsockopt_ip_multicast_loop) CALL5(getsockopt_ip_multicast_ttl) CALL5(getsockopt_ip_multicast_loop)
CALL6(copy_file_range) CALL6(preadv2) CALL6(pwritev2) CALL6(sendto) CALL6(recvfrom)
