// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

// Mapping and unmapping memory.
//
// A program unmaps pages of 4 KiB, and macOS only whole pages of 16 KiB. So a host page goes once the program has given
// up all four of its own pages in it. The heap depends on both halves of that: it unmaps parts of a mapping, and most of
// its mappings end inside a host page, which would otherwise stay for good.

#include "runtime.h"

#include <mach/mach.h>
#include <stdatomic.h>
#include <sys/mman.h>

#define PAGE ((uint64_t)4096)

// The heap finds a segment from any address in it, so a segment starts at a multiple of its size.
#define SEGMENT ((uint64_t)0x200000)

static uint64_t down(uint64_t n, uint64_t unit) { return n & ~(unit - 1); }
static uint64_t up(uint64_t n, uint64_t unit) { return down(n + unit - 1, unit); }

// ---- Host pages that a program has only a part of

// A byte for each host page has a bit for each of the program's pages there, which is set if the program doesn't have
// that one. It is 0 for a host page that isn't mapped, or that the program has all of. One table is for 4 GiB of
// addresses, and is made when it is first needed.
typedef _Atomic(uint8_t) Missing;

#define TABLE_SPAN ((uint64_t)1 << 32)
#define TABLE_BYTES (TABLE_SPAN / HOST_PAGE)
#define ALL_MISSING 0xf

static _Atomic(Missing *) tables[ADDRESS_SPACE / TABLE_SPAN];

static void *map_anywhere(uint64_t size) {
    void *p = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    return p == MAP_FAILED ? NULL : p;
}

// The byte for the host page that has this address, or null if there is no memory for its table.
static Missing *missing_at(uint64_t address) {
    _Atomic(Missing *) *place = &tables[address / TABLE_SPAN];
    Missing *table = atomic_load_explicit(place, memory_order_acquire);
    if (!table) {
        Missing *fresh = map_anywhere(TABLE_BYTES);
        if (!fresh) return NULL;
        if (atomic_compare_exchange_strong_explicit(place, &table, fresh, memory_order_acq_rel, memory_order_acquire)) table = fresh;
        else munmap(fresh, TABLE_BYTES);
    }
    return &table[address % TABLE_SPAN / HOST_PAGE];
}

// The bits for the pages from `start` up to `end`, which are in one host page.
static uint8_t bits(uint64_t start, uint64_t end) {
    uint64_t host = down(start, HOST_PAGE);
    return (uint8_t)((1 << (end - host) / PAGE) - (1 << (start - host) / PAGE));
}

// Gives up pages in one host page, and tells whether the program has none left there. Threads may do this side by side,
// and then the last one is told. If there is no memory for the table, the host page stays.
static int gives_up_last(uint64_t start, uint64_t end) {
    Missing *missing = missing_at(start);
    if (!missing) return 0;
    uint8_t own = bits(start, end);
    uint8_t before = atomic_fetch_or_explicit(missing, own, memory_order_acq_rel);
    if ((before | own) != ALL_MISSING) return 0;
    // Nobody else looks at this until macOS gives the host page out again.
    atomic_store_explicit(missing, 0, memory_order_relaxed);
    return 1;
}

// ---- What a program calls

void *rattle_map_pages(uint64_t size) {
    // MIR allows an empty mapping, which has an address too.
    if (size == 0) size = 1;
    if (size > ADDRESS_SPACE) return NULL;
    uint64_t whole = up(size, HOST_PAGE);
    void *p;
    if (whole < SEGMENT) {
        p = map_anywhere(whole);
        if (!p) return NULL;
    } else {
        // This is `mmap`, with an alignment.
        vm_address_t address = 0;
        if (vm_map(mach_task_self(), &address, whole, SEGMENT - 1, VM_FLAGS_ANYWHERE, MEMORY_OBJECT_NULL, 0, FALSE, VM_PROT_DEFAULT, VM_PROT_ALL, VM_INHERIT_COPY)) return NULL;
        p = (void *)address;
    }
    uint64_t end = (uint64_t)p + up(size, PAGE), host_end = (uint64_t)p + whole;
    if (end < host_end) {
        Missing *missing = missing_at(end);
        if (!missing) { munmap(p, whole); return NULL; }
        atomic_store_explicit(missing, bits(end, host_end), memory_order_relaxed);
    }
    return p;
}

void rattle_unmap_pages(void *p, uint64_t size) {
    if (size == 0) return;
    uint64_t start = (uint64_t)p, end = start + up(size, PAGE);
    uint64_t from = up(start, HOST_PAGE), to = down(end, HOST_PAGE);
    if (from > to) {
        // All of it is inside one host page, which starts at `to`.
        if (gives_up_last(start, end)) munmap((void *)to, HOST_PAGE);
        return;
    }
    if (start < from && gives_up_last(start, from)) from -= HOST_PAGE;
    if (to < end && gives_up_last(to, end)) to += HOST_PAGE;
    if (from < to) munmap((void *)from, to - from);
}

// macOS can't move pages, and a program has to cope with a refusal.
void *rattle_remap_pages(void *p, uint64_t size, uint64_t new_size) { (void)p; (void)size; (void)new_size; return NULL; }
