// What this process has now. All but its memory are exact numbers, which show a leak that is smaller than a page.

#include <libproc.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <malloc/malloc.h>
#include <stdint.h>
#include <sys/resource.h>
#include <unistd.h>

// Its memory as macOS counts it against its limits, in pages of 16 KiB.
int64_t judge_footprint(void) {
    struct rusage_info_v4 usage;
    return proc_pid_rusage(getpid(), RUSAGE_INFO_V4, (rusage_info_t *)&usage) ? -1 : (int64_t)usage.ri_phys_footprint;
}

int64_t judge_open_files(void) {
    struct proc_fdinfo files[1024];
    int bytes = proc_pidinfo(getpid(), PROC_PIDLISTFDS, 0, files, sizeof files);
    // If all of it is full, there may be more.
    return bytes <= 0 || (size_t)bytes >= sizeof files ? -1 : bytes / (int64_t)sizeof files[0];
}

int64_t judge_threads(void) {
    struct proc_taskinfo info;
    return proc_pidinfo(getpid(), PROC_PIDTASKINFO, 0, &info, sizeof info) == sizeof info ? info.pti_threadnum : -1;
}

// The bytes that C has allocated and not freed. The heap of Rattle isn't among them, but takes its memory in regions.
int64_t judge_allocated(void) { return (int64_t)mstats().bytes_used; }

// The kernel's objects that it has names for, such as threads.
int64_t judge_ports(void) {
    mach_port_name_array_t names;
    mach_port_type_array_t types;
    mach_msg_type_number_t count, type_count;
    if (mach_port_names(mach_task_self(), &names, &count, &types, &type_count)) return -1;
    vm_deallocate(mach_task_self(), (vm_address_t)names, count * sizeof *names);
    vm_deallocate(mach_task_self(), (vm_address_t)types, type_count * sizeof *types);
    return count;
}

// The stretches of addresses that have something: stacks, heaps and files.
int64_t judge_regions(void) {
    int64_t count = 0;
    mach_vm_address_t at = 0;
    for (;; count++) {
        mach_vm_size_t size;
        vm_region_basic_info_data_64_t info;
        mach_msg_type_number_t length = VM_REGION_BASIC_INFO_COUNT_64;
        mach_port_t object;
        if (mach_vm_region(mach_task_self(), &at, &size, VM_REGION_BASIC_INFO_64, (vm_region_info_t)&info, &length, &object)) return count;
        at += size;
    }
}
