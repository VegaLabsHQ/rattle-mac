// A file with no name, for what a program writes. `cases.c` and `batch.c` use it.

#pragma once

#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

// Opens it in the folder that `TMPDIR` names, as all other programs here do. A judge that may write only to its own folder sets that.
// Gives a negative number, and says why, if it can't.
static int open_temporary(int flags) {
    const char *folder = getenv("TMPDIR");
    char name[PATH_MAX];
    int size = snprintf(name, sizeof name, "%s/vega-XXXXXX", folder && *folder ? folder : "/tmp");
    int file = size > 0 && (size_t)size < sizeof name ? mkostemp(name, flags) : -1;
    if (file < 0 || unlink(name)) { perror(name); return -1; }
    return file;
}
