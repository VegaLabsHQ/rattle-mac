// Tests of mapping and unmapping. Every size and place here is one that MIR allows.

#include "test.h"

#include <mach/mach.h>
#include <stdatomic.h>
#include <string.h>

#define PAGE 4096
#define HOST 16384
#define MIB (1 << 20)

// The kernel reads the byte, so there is no fault if it isn't there.
static int is_mapped(const char *p) {
    char byte;
    vm_size_t size;
    return vm_read_overwrite(mach_task_self(), (vm_address_t)p, 1, (vm_address_t)&byte, &size) == KERN_SUCCESS;
}
static void fill(char *p, size_t size, int seed) { for (size_t i = 0; i < size; i++) p[i] = (char)(i * 31 + i / PAGE + (size_t)seed); }
static void check(const char *p, size_t start, size_t end, int seed) { for (size_t i = start; i < end; i++) if (p[i] != (char)(i * 31 + i / PAGE + (size_t)seed)) fail(__FILE__, __LINE__, "a byte that wasn't unmapped, at", (int64_t)i, seed); }

TEST(unmapping_part) {
    char *p = rattle_map_pages(64 << 10);
    fill(p, 64 << 10, 1);
    rattle_unmap_pages(p, PAGE);
    check(p, PAGE, 64 << 10, 1);
    // From inside one host page to inside another, with one whole one between them.
    rattle_unmap_pages(p + 3 * PAGE, 7 * PAGE);
    check(p, PAGE, 3 * PAGE, 1);
    check(p, 10 * PAGE, 64 << 10, 1);
    HOLDS(is_mapped(p) && !is_mapped(p + HOST) && is_mapped(p + 2 * HOST));
    // What is left goes with its last page.
    rattle_unmap_pages(p + PAGE, 2 * PAGE);
    HOLDS(!is_mapped(p) && is_mapped(p + 2 * HOST));
    check(p, 10 * PAGE, 64 << 10, 1);
    rattle_unmap_pages(p + 10 * PAGE, 6 * PAGE);
    HOLDS(!is_mapped(p + 2 * HOST) && !is_mapped(p + 3 * HOST));
}

// All 24 orders of the four pages of a host page, twice, since the second time the same host page starts afresh.
TEST(unmapping_in_any_order) {
    for (int round = 0; round < 48; round++) {
        int rest[] = {0, 1, 2, 3}, code = round % 24;
        char *p = rattle_map_pages(HOST);
        fill(p, HOST, round);
        for (int left = 4; left > 0; left--) {
            int pick = code % left;
            code /= left;
            for (int i = 0; i < left; i++) check(p, (size_t)rest[i] * PAGE, (size_t)(rest[i] + 1) * PAGE, round);
            HOLDS(is_mapped(p));
            rattle_unmap_pages(p + rest[pick] * PAGE, PAGE);
            rest[pick] = rest[left - 1];
        }
        HOLDS(!is_mapped(p));
    }
}

// The heap's segments have 2 MiB less 16 bytes, and its large blocks a multiple of 512 KiB, or 4 KiB more.
static const uint64_t sizes[] = {1, 24, PAGE - 1, PAGE, PAGE + 1, 10240, 3 * PAGE, HOST - 1, HOST, HOST + 1, 5 * PAGE, 512 << 10, (512 << 10) + PAGE,
    2 * MIB - HOST, 2 * MIB - HOST + 1, 2 * MIB - 16, 2 * MIB, 2 * MIB + 1, 2 * MIB + PAGE, 4 * MIB - 16, 7 * MIB + PAGE};

TEST(mapping_sizes) {
    for (size_t i = 0; i < sizeof sizes / sizeof *sizes; i++) {
        uint64_t size = sizes[i];
        char *p = rattle_map_pages(size);
        HOLDS(p);
        IS((uintptr_t)p % PAGE, 0);
        // A segment is found from any address in it.
        if (size > 2 * MIB - HOST) IS((uintptr_t)p % (2 * MIB), 0);
        for (uint64_t k = 0; k < size; k++) if (p[k]) fail(__FILE__, __LINE__, "a byte of a new mapping", p[k], 0);
        fill(p, size, 3);
        // The program's last page goes first, and then the rest as one.
        uint64_t last = (size - 1) / PAGE * PAGE;
        if (last && i % 2) { rattle_unmap_pages(p + last, size - last); check(p, 0, last, 3); }
        rattle_unmap_pages(p, last && i % 2 ? last : size);
        for (uint64_t k = 0; k < size; k += PAGE) HOLDS(!is_mapped(p + k));
        HOLDS(!is_mapped(p + size - 1));
    }
    // An empty mapping has an address.
    HOLDS(rattle_map_pages(0));
    rattle_unmap_pages(NULL, 0);
}

TEST(mapping_again) {
    struct memory before = {0};
    for (int round = 0; round < 20200; round++) {
        if (round == 200) before = measure_memory();
        for (size_t i = 0; i < sizeof sizes / sizeof *sizes; i++) {
            char *p = rattle_map_pages(sizes[i]);
            p[0] = p[sizes[i] - 1] = 1;
            rattle_unmap_pages(p, sizes[i]);
        }
    }
    struct memory after = measure_memory();
    fprintf(stderr, "%d mappings: used %+lld bytes, mapped %+lld bytes\n", 20000 * (int)(sizeof sizes / sizeof *sizes), after.used - before.used, after.mapped - before.mapped);
    // One host page that stayed for each size would be 20,000 of them.
    if (!IS_SANITIZED) HOLDS((int64_t)(after.used - before.used) < 4 << 20 && (int64_t)(after.mapped - before.mapped) < 4 << 20);
}

// Four threads give up one page each of the same host page, and one of them has to unmap it.
#define ROUNDS 20000
static _Atomic(char *) shared;
static _Atomic uint32_t round_number, arrived;
static void give_up_one(int index) {
    for (uint32_t round = 1; round <= ROUNDS; round++) {
        if (index == 4) {
            char *p = rattle_map_pages(HOST);
            fill(p, HOST, 5);
            arrived = 0;
            shared = p;
            round_number = round;
            rattle_wake((uint32_t *)&round_number, UINT32_MAX);
            for (uint32_t seen; (seen = arrived) != 4;) rattle_wait((uint32_t *)&arrived, seen, 0, 0);
            HOLDS(!is_mapped(p));
            continue;
        }
        for (uint32_t seen; (seen = round_number) != round;) rattle_wait((uint32_t *)&round_number, seen, 0, 0);
        char *p = shared;
        check(p, (size_t)index * PAGE, (size_t)(index + 1) * PAGE, 5);
        rattle_unmap_pages(p + index * PAGE, PAGE);
        arrived++;
        rattle_wake((uint32_t *)&arrived, 1);
    }
}
TEST(unmapping_side_by_side) { run_threads(5, give_up_one); }

TEST(refused_mappings) {
    static const uint64_t too_large[] = {(uint64_t)1 << 47, ((uint64_t)1 << 47) + 1, (uint64_t)1 << 62, UINT64_MAX - HOST, UINT64_MAX - PAGE, UINT64_MAX};
    for (size_t i = 0; i < sizeof too_large / sizeof *too_large; i++) IS(AT(rattle_map_pages(too_large[i])), 0);
    char *p = rattle_map_pages(HOST);
    fill(p, HOST, 9);
    IS(AT(rattle_remap_pages(p, HOST, 2 * HOST)), 0);
    check(p, 0, HOST, 9);
    rattle_unmap_pages(p, HOST);
}
