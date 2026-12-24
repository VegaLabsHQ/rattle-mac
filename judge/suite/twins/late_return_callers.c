// The twin of `tests/ffi/late_return/callers.c` for macOS. That declares coroutines only with this definition, and has marked them as
// old. Of semaphores it has only those with a name, so `sem_init` fails, and those of Dispatch are here in their place. The judge puts
// the official file beside this one.

#define _XOPEN_SOURCE 700
#define _DARWIN_C_SOURCE
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

#include <dispatch/dispatch.h>
#include <semaphore.h>

#define sem_t dispatch_semaphore_t
#define sem_init(place, is_shared, count) (*(place) = dispatch_semaphore_create(count))
#define sem_post(place) dispatch_semaphore_signal(*(place))
#define sem_wait(place) dispatch_semaphore_wait(*(place), DISPATCH_TIME_FOREVER)

#include "callers.c"
