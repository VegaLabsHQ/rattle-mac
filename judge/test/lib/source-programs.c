// One program for each way in which a case can end. It takes the number of the case from its standard input, as the cases do.

#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static void *count(void *p) { ++*(int *)p; return p; }

static void *sleep_long(void *p) { sleep(60); return p; }

int main(int argc, char **argv) {
    int number = 0;
    if (scanf("%d", &number) != 1 || argc != 2 || strcmp(argv[1], ".")) return 100;
    struct stat about;
    setvbuf(stdout, NULL, _IONBF, 0);
    switch (number) {
    case 1: printf("one\ntwo\n"); fprintf(stderr, "said"); return 7;
    // The files are those that `files.rt` expects, and are new for each case.
    case 2: case 3: {
        int is_there = !stat("text", &about) && !stat("folder/long", &about) && !stat("link", &about) && stat("dangling", &about) && stat("new", &about);
        fclose(fopen("new", "w"));
        printf("%d", is_there);
        return 0;
    }
    case 4: raise(SIGILL); return 0;
    case 5: raise(SIGTRAP); return 0;
    case 6: abort();
    case 7: for (;;) {}
    case 8: for (static char much[1 << 16];;) write(1, much, sizeof much);
    // This is how macOS ends a program that takes more memory than it may. None is taken here.
    case 9: raise(SIGKILL); return 0;
    case 10: for (pthread_t thread;;) if (pthread_create(&thread, NULL, sleep_long, NULL)) return 101;
    case 11: {
        int counted = 0;
        for (int i = 0; i < 100; i++) {
            pthread_t thread;
            if (pthread_create(&thread, NULL, count, &counted) || pthread_join(thread, NULL)) return 101;
        }
        printf("%d", counted);
        return 0;
    }
    default: return 102;
    }
}
