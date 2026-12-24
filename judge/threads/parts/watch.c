// For `stack.rs`: maps a file right below the guard of a thread's stack, so that whoever has started this program can see whether
// anything was written there. Nothing in the process could tell after an overflow has ended it.

#include <fcntl.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

// As a shell tells of a program that a signal has ended. macOS writes no crash report then.
static void end(int number) { _exit(128 + number); }

void judge_end_quietly(void) {
    const int numbers[] = {SIGTRAP, SIGILL, SIGSEGV, SIGBUS, SIGABRT};
    // The runtime has handlers of its own for the two of a bad address.
    for (int i = 0; i < 5; i++) if (numbers[i] != SIGSEGV && numbers[i] != SIGBUS) signal(numbers[i], end);
}

// The lowest address of the guard below this thread's stack, or 0 if there is none.
static uint64_t guard_start(uint64_t *stack_end) {
    pthread_t self = pthread_self();
    *stack_end = (uint64_t)pthread_get_stackaddr_np(self) - pthread_get_stacksize_np(self);
    mach_vm_address_t at = *stack_end - 1;
    mach_vm_size_t size = 0;
    vm_region_basic_info_data_64_t info;
    mach_msg_type_number_t count = VM_REGION_BASIC_INFO_COUNT_64;
    mach_port_t object;
    if (mach_vm_region(mach_task_self(), &at, &size, VM_REGION_BASIC_INFO_64, (vm_region_info_t)&info, &count, &object)) return 0;
    if (at >= *stack_end || info.protection != VM_PROT_NONE) return 0;
    return at;
}

// Where `judge_keep_free` has kept addresses free.
static mach_vm_address_t kept;

// Keeps addresses free right above the first thread's stack, for `judge_watch_below` in the next thread. Its stack would be there
// otherwise, and below its guard would be the first thread's frames.
int judge_keep_free(uint64_t size) {
    kept = (mach_vm_address_t)pthread_get_stackaddr_np(pthread_self());
    mach_vm_size_t region = 0;
    vm_region_basic_info_data_64_t info;
    mach_msg_type_number_t count = VM_REGION_BASIC_INFO_COUNT_64;
    mach_port_t object;
    mach_vm_address_t at = kept - 1;
    if (mach_vm_region(mach_task_self(), &at, &region, VM_REGION_BASIC_INFO_64, (vm_region_info_t)&info, &count, &object)) return -1;
    kept = at + region;
    return mach_vm_allocate(mach_task_self(), &kept, size, VM_FLAGS_FIXED) ? -2 : 0;
}

// Gives the size of the guard, or the negative number of the step that failed.
int64_t judge_watch_below(int file) {
    uint64_t stack_end, guard = guard_start(&stack_end);
    if (!guard) return -1;
    struct stat about;
    if (fstat(file, &about)) return -2;
    uint64_t size = (uint64_t)about.st_size;
    mach_vm_address_t below = guard - size;
    // This fails if anything else is there already, which `mmap` would replace.
    if (below != kept && mach_vm_allocate(mach_task_self(), &below, size, VM_FLAGS_FIXED)) return -3;
    if (mmap((void *)below, size, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, file, 0) == MAP_FAILED) return -4;
    return (int64_t)(stack_end - guard);
}

// Writes where a frame would that had stepped over the guard. The test has to see it.
void judge_step_over(void) {
    uint64_t stack_end, guard = guard_start(&stack_end);
    *(volatile char *)(guard - 100) = 1;
}
