// Calls from C, which may come on any thread. Each starts with `rattle_enter`.
//
// Such a call runs on its caller's stack, as any function of C does. What the program needs of a thread besides that is
// made ready at the first call there, and is undone when the thread ends.

#include "runtime.h"

#include <mach-o/dyld.h>
#include <pthread.h>
#include <signal.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

// ---- What a program was started with

// A library has no arguments and no variables, and these lists of none need no code that runs first. So C may call a
// library at any time, even from a constructor. The `main` of a program puts its own in their place.
static const char no_text[1];
static const uintptr_t no_places[2];
uintptr_t rattle_input_bounds[6] = {
    (uintptr_t)no_text, (uintptr_t)no_text, (uintptr_t)no_text,
    (uintptr_t)&no_places[0], (uintptr_t)&no_places[1], (uintptr_t)&no_places[2],
};

// A thread that one of C's constructors has started may look at this at any time.
static _Atomic unsigned char has_main_begun;

// ---- Threads

// A thread is `NEW` until its first call. All thread locals of the program are zeros then.
enum { NEW, READY, ENDED };

static _Thread_local struct {
    // How many calls from C haven't returned yet.
    uint64_t open;
    // The stack that this file gave the thread for the handler of a fault, or null.
    struct fault_stack *stack;
    int state;
} thread;

void rattle_begin_main(void) {
    rattle_begin_thread();
    has_main_begun = 1;
}

void rattle_begin_thread(void) { thread.state = READY; }
void rattle_end_thread(void) { thread.state = ENDED; }

// Lets the handler of a fault run on this thread. Without a stack of its own, it can't once the thread's is full.
static void give_fault_stack(void) {
    rattle_unblock_faults();
    stack_t now;
    // C may have given the thread one already, which does as well.
    if (sigaltstack(NULL, &now) || !(now.ss_flags & SS_DISABLE)) return;
    void *stack = mmap(NULL, sizeof(struct fault_stack), PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    if (stack == MAP_FAILED) rattle_abort(HEAP_OVERFLOWED);
    thread.stack = stack;
    rattle_watch_stack(stack);
}

static void take_fault_stack(void) {
    if (!thread.stack) return;
    stack_t now;
    // If this fails, a handler of C's has called `exit`, and this runs on the stack itself.
    if (!sigaltstack(NULL, &now) && now.ss_sp == thread.stack && !rattle_replace_stack((stack_t){.ss_flags = SS_DISABLE})) return;
    munmap(thread.stack, sizeof *thread.stack);
    thread.stack = NULL;
}

// Ends the program's part of a thread that C started. macOS calls this before it frees the thread locals. The destructor
// of a pthread key would come too late: by then, each thread local reads as in a new thread.
static void end_foreign_thread(void *p) {
    const struct rattle_program *program = p;
    // `exit` calls this too, for the thread that it is called on. If that thread is in a call from C, the call may have lent
    // a thread local to other threads, which go on. So nothing is dropped.
    if (thread.open) return;
    if (program->drop_locals) program->drop_locals();
    take_fault_stack();
    thread.state = ENDED;
}

__attribute__((cold, noinline)) static void make_ready(const struct rattle_program *program) {
    if (!program->is_library && !has_main_begun) {
        static const char message[] = "fatal: C called the program before its `main` began\n";
        write(2, message, sizeof message - 1);
        rattle_abort(PANICKED);
    }
    // One of C's own destructors makes this call. It gets new thread locals, and those are dropped once more.
    if (thread.state == ENDED) program->clear_locals();
    thread.state = READY;
    // The first thread ends with the process, which drops nothing.
    if (pthread_main_np()) return;
    _tlv_atexit(end_foreign_thread, (void *)program);
    if (rattle_is_catching_overflows()) give_fault_stack();
}

uint64_t *rattle_enter(const struct rattle_program *program) {
    if (__builtin_expect(thread.state != READY, 0)) make_ready(program);
    thread.open++;
    return &thread.open;
}
