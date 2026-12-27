// Runs a test, and ends it if it takes more than its share of this computer. It exits as the test does.
//
// usage: guard [--crash-reports] THREADS PROCESSES MEBIBYTES WRITTEN COMMAND [ARGUMENT]...
//        guard --address-space    prints how many KiB of addresses a program has that has asked for none
//
// WRITTEN is how many MiB it may write to files. What it prints should go to one too, since nothing counts what goes to a pipe.
//
// A program that was compiled wrongly may do anything that a program can. One that starts threads without end makes macOS
// panic when it has 6,144 of them, and macOS has no limit that a parent could set. So this looks every few milliseconds at
// all processes of its group, and at all that those have started in groups of their own. It has to be the first of its group.
// Nothing of them is left when the test has ended, when the process has ended that started this, or when this gets a SIGTERM.
//
// The official tests also check that a program ends by the signal of an abort. macOS would write a crash report for each,
// which takes longer than the test and stays in the user's folder. It asks a port of the process first, which each process
// has from its parent. Here that port says that all is dealt with. With `--crash-reports` macOS writes them, for a test that reads them.

#include <errno.h>
#include <libproc.h>
#include <mach/mach.h>
#include <pthread.h>
#include <pthread/qos.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/proc.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

extern char **environ;

// What this exits with if it has ended the test. A shell uses the numbers from 126 on, and no test expects this one.
#define ENDED 125
#define LOOK_AGAIN 2000
#define MOST_LISTED 4096

static void check(int is_right, const char *what) {
    if (is_right) return;
    fprintf(stderr, "guard: %s: %s\n", what, strerror(errno));
    exit(ENDED);
}

static void check_mach(kern_return_t result, const char *what) {
    if (result == KERN_SUCCESS) return;
    fprintf(stderr, "guard: %s: %s\n", what, mach_error_string(result));
    exit(ENDED);
}

// ---- Crashes

// What the kernel sends of a crash. Only the header matters for the answer. See mach_exception_raise_identity_protected in
// <mach/mach_exc.defs>.
struct crash {
    mach_msg_header_t header;
    char rest[1024];
};

struct answer {
    mach_msg_header_t header;
    NDR_record_t format;
    kern_return_t result;
};

// The number of an answer is that of its question and this.
#define ANSWER 100

static void *answer_crashes(void *argument) {
    mach_port_t port = (mach_port_t)(uintptr_t)argument;
    for (;;) {
        struct crash crash = {0};
        check_mach(mach_msg(&crash.header, MACH_RCV_MSG, 0, sizeof crash, port, MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL), "a crash");
        struct answer answer = {
            .header = {
                .msgh_bits = MACH_MSGH_BITS(MACH_MSGH_BITS_REMOTE(crash.header.msgh_bits), 0),
                .msgh_size = sizeof answer,
                .msgh_remote_port = crash.header.msgh_remote_port,
                .msgh_id = crash.header.msgh_id + ANSWER,
            },
            .format = NDR_record,
            .result = KERN_SUCCESS,
        };
        // The process may be gone already.
        mach_msg(&answer.header, MACH_SEND_MSG, sizeof answer, 0, MACH_PORT_NULL, MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL);
        mach_msg_destroy(&crash.header);
    }
}

static mach_port_t crash_port(void) {
    mach_port_t port;
    check_mach(mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &port), "a port");
    check_mach(mach_port_insert_right(mach_task_self(), port, port, MACH_MSG_TYPE_MAKE_SEND), "a port");
    pthread_t thread;
    check(!pthread_create(&thread, NULL, answer_crashes, (void *)(uintptr_t)port), "a thread");
    return port;
}

// ---- Limits

struct share { uint64_t threads, processes, bytes, written; };

// A process that belongs to the test. Its number is another one's after its end, so the time of its start belongs to it.
struct member { pid_t pid; uint64_t start; };

// A process stays here until it has ended, also if the one that started it has ended before.
static struct member members[MOST_LISTED];
static size_t member_count;

// The groups that members were in. One may outlive its first process, and then nothing else leads to the rest of it. No new process gets
// the number of a group that is there.
static pid_t groups[MOST_LISTED];
static size_t group_count;

// When a process started, or 0 if it has ended.
static uint64_t start_of(pid_t pid) {
    struct proc_bsdinfo info;
    if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof info) != sizeof info || info.pbi_status == SZOMB) return 0;
    return info.pbi_start_tvsec * 1000000 + info.pbi_start_tvusec;
}

static void add_member(pid_t pid) {
    if (pid == 0 || pid == getpid()) return;
    for (size_t i = 0; i < member_count; i++) if (members[i].pid == pid) return;
    uint64_t start = start_of(pid);
    // More than fit here are too many for any test, and the first look at them ends it.
    if (start && member_count < MOST_LISTED) members[member_count++] = (struct member){pid, start};
}

// Adds the processes of a group, or those that a process has started. Gives how many there are.
static size_t add_members(uint32_t kind, pid_t of) {
    static pid_t found[MOST_LISTED];
    int bytes = proc_listpids(kind, (uint32_t)of, found, sizeof found);
    check(bytes >= 0, "the processes of the test");
    size_t count = (size_t)bytes / sizeof *found;
    for (size_t i = 0; i < count; i++) add_member(found[i]);
    return count;
}

static int is_member(pid_t pid) {
    for (size_t i = 0; i < member_count; i++) if (members[i].pid == pid) return 1;
    return 0;
}

// Adds the group of a member with all that is in it, but not one that others have made, which a program may join.
static void add_group(pid_t group) {
    if (group <= 0 || group == getpgrp() || group_count == MOST_LISTED) return;
    for (size_t i = 0; i < group_count; i++) if (groups[i] == group) return;
    // It has the number of its first process.
    if (!is_member(group) && start_of(group)) return;
    groups[group_count++] = group;
    add_members(PROC_PGRP_ONLY, group);
}

static void find_members(void) {
    size_t left = 0;
    for (size_t i = 0; i < member_count; i++) if (start_of(members[i].pid) == members[i].start) members[left++] = members[i];
    member_count = left;
    left = 0;
    for (size_t i = 0; i < group_count; i++) if (add_members(PROC_PGRP_ONLY, groups[i])) groups[left++] = groups[i];
    group_count = left;
    add_members(PROC_PGRP_ONLY, getpgrp());
    add_members(PROC_PPID_ONLY, getpid());
    // This also goes to those that it adds.
    for (size_t i = 0; i < member_count; i++) {
        add_members(PROC_PPID_ONLY, members[i].pid);
        add_group(getpgid(members[i].pid));
    }
}

// What the test uses now, without this process.
static struct share used_by_members(void) {
    find_members();
    struct share used = {.processes = member_count};
    for (size_t i = 0; i < member_count; i++) {
        // One that has ended meanwhile has nothing.
        struct proc_taskinfo task;
        if (proc_pidinfo(members[i].pid, PROC_PIDTASKINFO, 0, &task, sizeof task) == sizeof task) used.threads += (uint64_t)task.pti_threadnum;
        struct rusage_info_v4 usage;
        if (!proc_pid_rusage(members[i].pid, RUSAGE_INFO_V4, (rusage_info_t *)&usage)) {
            used.bytes += usage.ri_phys_footprint;
            used.written += usage.ri_logical_writes;
        }
    }
    return used;
}

// Ends all of the test, but not this process.
static void end_members(void) {
    // Others may start while this goes on, so it goes on until there are none.
    for (find_members(); member_count; find_members()) {
        for (size_t i = 0; i < member_count; i++) if (start_of(members[i].pid) == members[i].start) kill(members[i].pid, SIGKILL);
        while (waitpid(-1, NULL, WNOHANG) > 0) {}
        usleep(LOOK_AGAIN);
    }
}

static volatile sig_atomic_t must_end;
static void end_soon(int signal) { (void)signal; must_end = 1; }

static void check_share(const char *what, uint64_t used, uint64_t most) {
    if (used <= most) return;
    end_members();
    fprintf(stderr, "guard: ended for its %s, since it had %llu and may have %llu\n", what, used, most);
    exit(ENDED);
}

static uint64_t number(const char *text) {
    char *rest;
    unsigned long long value = strtoull(text, &rest, 10);
    if (*text && !*rest && value) return value;
    fprintf(stderr, "guard: `%s` is no limit\n", text);
    exit(ENDED);
}

// macOS counts these against `ulimit -v`: its libraries, which all programs share, and what it keeps free.
static int print_address_space(void) {
    task_vm_info_data_t info;
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    check_mach(task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count), "the address space");
    printf("%llu\n", info.virtual_size >> 10);
    return 0;
}

int main(int count, char **words) {
    if (count == 2 && !strcmp(words[1], "--address-space")) return print_address_space();
    int has_reports = count > 1 && !strcmp(words[1], "--crash-reports");
    count -= has_reports;
    words += has_reports;
    if (count < 6) {
        fprintf(stderr, "usage: guard [--crash-reports] THREADS PROCESSES MEBIBYTES WRITTEN COMMAND [ARGUMENT]...\n       guard --address-space\n");
        return ENDED;
    }
    struct share most = {number(words[1]), number(words[2]), number(words[3]) << 20, number(words[4]) << 20};
    pid_t parent = getppid();
    // Another group would be ended too.
    if (getpgrp() != getpid()) {
        fprintf(stderr, "guard: it has to be the first process of its group\n");
        return ENDED;
    }
    // The tests may keep every core busy, and this has to run meanwhile.
    check(!pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0), "the priority");

    posix_spawnattr_t attributes;
    check(!posix_spawnattr_init(&attributes), "the attributes");
    // With this behavior the kernel tells of a crash and gives no control of the process. It kills whoever asks for that of a
    // program that is Apple's.
    exception_behavior_t behavior = (exception_behavior_t)(EXCEPTION_IDENTITY_PROTECTED | MACH_EXCEPTION_CODES);
    if (!has_reports) check(!posix_spawnattr_setexceptionports_np(&attributes, EXC_MASK_CRASH, crash_port(), behavior, THREAD_STATE_NONE), "the port of crashes");
    check(signal(SIGTERM, end_soon) != SIG_ERR, "the signal");
    pid_t test;
    errno = posix_spawn(&test, words[5], NULL, &attributes, words + 5, environ);
    check(!errno, words[5]);

    for (;;) {
        int status;
        pid_t ended = waitpid(test, &status, WNOHANG);
        check(ended >= 0, "the test");
        if (ended == test || getppid() != parent || must_end) {
            end_members();
            return ended != test ? ENDED : WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
        }
        uint64_t before = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        struct share used = used_by_members();
        check_share("threads", used.threads, most.threads);
        check_share("processes", used.processes, most.processes);
        check_share("bytes", used.bytes, most.bytes);
        check_share("bytes written", used.written, most.written);
        // A test with many processes takes longer to look at. This never takes more than a fifth of one core for that.
        uint64_t took = (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - before) / 1000;
        usleep((useconds_t)(took * 4 > LOOK_AGAIN ? took * 4 : LOOK_AGAIN));
    }
}
