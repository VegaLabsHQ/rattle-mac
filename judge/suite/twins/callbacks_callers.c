// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by VegaLabs from `rattle/tests/ffi/callbacks/callers.c` of the official source (ORIGINS.md).

// The twin of `tests/ffi/callbacks/callers.c` for Apple's ARM64. Two things differ from that file:
//
// - `call_here` has values in all registers that a function has to keep there. Those of the official file are of x86-64.
// - The threads and coroutines have stacks of 8 MiB. The official runtime lends such a call a larger stack of its own, and the
//   official file gives each only 32 KiB. Here a call runs on its caller's stack (`runtime/README.md`).

// macOS declares coroutines only with this.
#define _XOPEN_SOURCE 700

#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <ucontext.h>

#pragma clang diagnostic ignored "-Wdeprecated-declarations"

#define STACK ((size_t)8 << 20)

typedef uint64_t (*Callback)(uint64_t);

static _Atomic uint64_t dropped;

uint64_t add_to_dropped(uint64_t amount) { return dropped += amount; }

// Whoever calls this counts on the same registers, so they are kept here too. Each gets a value of its own for the call, and the
// sum of those is only right if none has changed.
__attribute__((naked)) uint64_t call_here(Callback callback, uint64_t argument) {
    __asm__(
        "stp x29, x30, [sp, #-176]!\n"
        "stp x19, x20, [sp, #16]\n stp x21, x22, [sp, #32]\n stp x23, x24, [sp, #48]\n stp x25, x26, [sp, #64]\n stp x27, x28, [sp, #80]\n"
        "stp d8, d9, [sp, #96]\n stp d10, d11, [sp, #112]\n stp d12, d13, [sp, #128]\n stp d14, d15, [sp, #144]\n"
        "mov x29, sp\n"
        "mov x19, #0x1\n mov x20, #0x10\n mov x21, #0x100\n mov x22, #0x1000\n mov x23, #0x10000\n"
        "mov x24, #0x100000\n mov x25, #0x1000000\n mov x26, #0x10000000\n mov x27, #0x100000000\n mov x28, #0x1000000000\n"
        "fmov d8, x19\n fmov d9, x20\n fmov d10, x21\n fmov d11, x22\n fmov d12, x23\n fmov d13, x24\n fmov d14, x25\n fmov d15, x26\n"
        "mov x8, x0\n mov x0, x1\n blr x8\n"
        "add x9, x19, x20\n add x9, x9, x21\n add x9, x9, x22\n add x9, x9, x23\n"
        "add x9, x9, x24\n add x9, x9, x25\n add x9, x9, x26\n add x9, x9, x27\n add x9, x9, x28\n"
        "mov x10, #0x1111\n movk x10, #0x1111, lsl #16\n movk x10, #0x11, lsl #32\n cmp x9, x10\n b.ne 1f\n"
        "fmov x9, d8\n fmov x11, d9\n add x9, x9, x11\n fmov x11, d10\n add x9, x9, x11\n fmov x11, d11\n add x9, x9, x11\n"
        "fmov x11, d12\n add x9, x9, x11\n fmov x11, d13\n add x9, x9, x11\n fmov x11, d14\n add x9, x9, x11\n fmov x11, d15\n add x9, x9, x11\n"
        "mov w10, #0x1111\n movk w10, #0x1111, lsl #16\n cmp x9, x10\n b.ne 1f\n"
        "ldp x19, x20, [sp, #16]\n ldp x21, x22, [sp, #32]\n ldp x23, x24, [sp, #48]\n ldp x25, x26, [sp, #64]\n ldp x27, x28, [sp, #80]\n"
        "ldp d8, d9, [sp, #96]\n ldp d10, d11, [sp, #112]\n ldp d12, d13, [sp, #128]\n ldp d14, d15, [sp, #144]\n"
        "ldp x29, x30, [sp], #176\n ret\n"
        "1: bl _abort\n");
}

static void *call_twice(void *callback) {
    call_here(callback, 1);
    return (void *)call_here(callback, 2);
}

uint64_t call_twice_on_new_thread(Callback callback) {
    pthread_attr_t attributes;
    pthread_attr_init(&attributes);
    pthread_attr_setstacksize(&attributes, STACK);

    pthread_t thread;
    void *result;
    if (pthread_create(&thread, &attributes, call_twice, callback) || pthread_join(thread, &result)) abort();
    pthread_attr_destroy(&attributes);
    return (uint64_t)result;
}

static void call_once(void *callback) { call_here(callback, 1); }

void call_as_this_thread_ends(Callback callback) {
    pthread_key_t key;
    if (pthread_key_create(&key, call_once) || pthread_setspecific(key, callback)) abort();
}

static ucontext_t scheduler, coroutines[2];
static char stacks[2][STACK];
static Callback body;
static uint64_t total;

static void run_coroutine(int index) {
    uint64_t result = call_here(body, (uint64_t)index);
    total += result;
}

void suspend(uint64_t index) { swapcontext(&coroutines[index], &scheduler); }

// Each call suspends once, so the first to start is also the first to return.
uint64_t call_on_two_coroutines(Callback callback) {
    body = callback;
    total = 0;
    for (int index = 0; index < 2; index++) {
        getcontext(&coroutines[index]);
        coroutines[index].uc_stack = (stack_t){.ss_sp = stacks[index], .ss_size = sizeof stacks[index]};
        coroutines[index].uc_link = &scheduler;
        makecontext(&coroutines[index], (void (*)(void))run_coroutine, 1, index);
    }
    for (int turn = 0; turn < 4; turn++) swapcontext(&scheduler, &coroutines[turn % 2]);
    return total;
}
