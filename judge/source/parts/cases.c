// Runs the cases of a random program, each in a process and in a folder of its own.
//
// usage: cases RESULTS FOLDER SECONDS PROGRAM CASE...
//
// The program reads the number of its case from its standard input. For each case RESULTS gets a line, and then what the program wrote
// to its standard output and to its standard error. The line has the case, how it ended, and the sizes of both. How it ended is the
// exit status as a shell gives it, or what it had too much of: `time`, `output`, `memory` or `threads`.
//
// A program that was compiled wrongly may do anything that a program can. So each has limits: on its time, its memory and its output
// here, and on its threads in `end.c`.

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <removefile.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

// In MiB. A limit of the address space would count what the heaps of our programs' threads only reserve.
#define MOST_MEMORY "1024"
#define MOST_OUTPUT ((rlim_t)4 << 20)

static void check(int is_right, const char *what) {
    if (is_right) return;
    perror(what);
    exit(1);
}

static void limit(int what, rlim_t most) {
    check(!setrlimit(what, &(struct rlimit){most, most}), "setrlimit");
}

static void write_file(const char *path, const char *bytes, size_t size) {
    int file = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
    check(file >= 0 && write(file, bytes, size) == (ssize_t)size && !close(file), path);
}

// The files that the cases of `files.rt` use by name. The names that it has besides these are of files that aren't there.
static void make_files(void) {
    static char longer[20000];
    memset(longer, 'l', sizeof longer);
    write_file("text", "first\nsecond\n", 13);
    write_file("binary", "\x00\xff\xfe\x80", 4);
    check(!mkdir("folder", 0755) && !mkdir("empty", 0755), "mkdir");
    write_file("folder/long", longer, sizeof longer);
    check(!symlink("text", "link") && !symlink("nowhere", "dangling") && !symlink("loop", "loop"), "symlink");
}

// Becomes the program, in the folder that this process is in. That is its only argument, as it is for the official tests.
__attribute__((noreturn)) static void become(const char *program, int input, int output, int errors, rlim_t seconds) {
    check(dup2(input, 0) == 0 && dup2(output, 1) == 1 && dup2(errors, 2) == 2, "dup2");
    limit(RLIMIT_CORE, 0);
    limit(RLIMIT_FSIZE, MOST_OUTPUT);
    // This holds even if the process that waits for this one is gone.
    limit(RLIMIT_CPU, seconds);
    // It becomes the program too, which macOS then ends with a signal if it takes more.
    char *const arguments[] = {"taskpolicy", "-m", MOST_MEMORY, (char *)program, ".", NULL}, *const environment[] = {NULL};
    execve("/usr/sbin/taskpolicy", arguments, environment);
    check(0, "/usr/sbin/taskpolicy");
    abort();
}

static int temporary_file(void) {
    char name[] = "/tmp/vega-cases-XXXXXX";
    int file = mkostemp(name, O_CLOEXEC);
    check(file >= 0 && !unlink(name), name);
    return file;
}

static void empty_file(int file) {
    check(!ftruncate(file, 0) && lseek(file, 0, SEEK_SET) == 0, "emptying a file");
}

enum { TIME = 1000, OUTPUT, MEMORY, THREADS };

// What `end.c` ends a program with that has too many threads.
#define TOO_MANY_THREADS 99

static const char *const reasons[] = {"time", "output", "memory", "threads"};

static int run(const char *program, const char *number, int output, int errors, int seconds) {
    int input[2], life[2];
    check(!pipe(input) && !pipe(life), "pipe");
    check(!fcntl(input[1], F_SETFD, FD_CLOEXEC) && !fcntl(life[0], F_SETFD, FD_CLOEXEC), "fcntl");
    check(write(input[1], number, strlen(number)) == (ssize_t)strlen(number) && !close(input[1]), "write");
    empty_file(output);
    empty_file(errors);
    pid_t child = fork();
    check(child >= 0, "fork");
    // Only the program has the other end of `life`, which closes when it ends.
    if (child == 0) become(program, input[0], output, errors, (rlim_t)seconds);
    close(input[0]);
    close(life[1]);
    int ended;
    do ended = poll(&(struct pollfd){.fd = life[0], .events = POLLIN}, 1, 10 * seconds * 1000);
    while (ended < 0 && errno == EINTR);
    check(ended >= 0, "poll");
    close(life[0]);
    if (ended == 0) kill(child, SIGKILL);
    int status;
    check(waitpid(child, &status, 0) == child, "waitpid");
    if (ended == 0) return TIME;
    if (WIFEXITED(status)) return WEXITSTATUS(status) == TOO_MANY_THREADS ? THREADS : WEXITSTATUS(status);
    switch (WTERMSIG(status)) {
    case SIGXCPU: return TIME;
    case SIGXFSZ: return OUTPUT;
    case SIGKILL: return MEMORY;
    default: return 128 + WTERMSIG(status);
    }
}

static void copy(int file, FILE *results) {
    static char bytes[1 << 16];
    ssize_t count;
    for (off_t at = 0; (count = pread(file, bytes, sizeof bytes, at)) != 0; at += count) check(count > 0 && fwrite(bytes, 1, (size_t)count, results) == (size_t)count, "copying an output");
}

int main(int argc, char **argv) {
    int seconds = argc >= 5 ? atoi(argv[3]) : 0;
    if (seconds <= 0) { fputs("usage: cases RESULTS FOLDER SECONDS PROGRAM CASE...\n", stderr); return 2; }
    const char *folder = argv[2], *program = argv[4];
    FILE *results = fopen(argv[1], "we");
    check(results != NULL, argv[1]);
    // The programs make files with modes of their own.
    umask(022);
    int output = temporary_file(), errors = temporary_file();
    for (int i = 5; i < argc; i++) {
        check(!mkdir(folder, 0755) && !chdir(folder), folder);
        make_files();
        int ended = run(program, argv[i], output, errors, seconds);
        check(!chdir("/"), "/");
        // A case may have taken away the right to list a folder.
        check(!removefile(folder, NULL, REMOVEFILE_RECURSIVE), folder);
        fprintf(results, "%s ", argv[i]);
        if (ended >= TIME) fputs(reasons[ended - TIME], results);
        else fprintf(results, "%d", ended);
        fprintf(results, " %lld %lld\n", lseek(output, 0, SEEK_END), lseek(errors, 0, SEEK_END));
        copy(output, results);
        copy(errors, results);
    }
    check(!fclose(results), argv[1]);
}
