/* C that uses only what Apple has published. clang calls functions of its own for some of it: to check a stack or a copy, and to divide
 * wide numbers. Those are in the libraries of macOS, and in no header. So this shows their names. */
#include <string.h>

/* An array on the stack that a function writes to is checked when the function ends, and so is a copy to it. */
int copy(const char *from, unsigned long size) {
    char to[64];
    memcpy(to, from, size);
    return to[size / 2];
}

/* Each page of a large frame is touched, by the function that finds the end of the stack. */
int spread(int (*use)(char *)) {
    char large[100000];
    return use(large);
}

unsigned __int128 divide(unsigned __int128 a, unsigned __int128 b) { return a / b; }
