// Runs operations of a program on many records of operands, for a test that knows the right results.
//
// A request on the input is four numbers and some bytes: which operation, how many records, how many bytes of
// operands and of results each has, and the operands of all. The answer is the results of all.

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>

unsigned char rattle_main(void);

static struct { uint64_t operation, count, input_size, output_size; } request;
static uint8_t *inputs, *outputs;
static uint64_t next_record;

static void check(int is_right, const char *what) {
    if (is_right) return;
    perror(what);
    exit(1);
}

__attribute__((noreturn)) void rattle_abort(int kind) {
    _exit(200 + kind);
}

uint64_t chosen(void) {
    return request.operation;
}

uint64_t *rattle_enter(const void *program) {
    static uint64_t open_calls;
    (void)program;
    return &open_calls;
}

// ---- The records, one after the other

_Bool advance(void) {
    return next_record++ < request.count;
}

const uint8_t *input(void) {
    return inputs + (next_record - 1) * request.input_size;
}

uint8_t *output(void) {
    return outputs + (next_record - 1) * request.output_size;
}

// ---- Memory at the edge of what a program may touch

#define PAGE ((size_t)16384)

static uint8_t *page;

// The page is between two that nothing may touch.
static void make_page(void) {
    uint8_t *all = mmap(NULL, PAGE * 3, PROT_NONE, MAP_ANON | MAP_PRIVATE, -1, 0);
    check(all != MAP_FAILED, "mmap");
    page = all + PAGE;
    check(!mprotect(page, PAGE, PROT_READ | PROT_WRITE), "mprotect");
}

// The first bytes of the page, or its last.
uint8_t *window(uint64_t is_last, uint64_t size) {
    return is_last ? page + PAGE - size : page;
}

int main(void) {
    make_page();
    while (fread(&request, sizeof request, 1, stdin) == 1) {
        size_t input_size = request.count * request.input_size, output_size = request.count * request.output_size;
        inputs = malloc(input_size);
        outputs = calloc(output_size, 1);
        check(inputs && outputs, "malloc");
        check(fread(inputs, 1, input_size, stdin) == input_size, "fread");
        next_record = 0;
        rattle_main();
        check(fwrite(outputs, 1, output_size, stdout) == output_size && !fflush(stdout), "fwrite");
        free(inputs);
        free(outputs);
    }
}
