// Calls two programs that are in one executable, and gives what the first says and four times what the second does.

#include <stdlib.h>

unsigned char first(void) __asm__("_first.rattle_main");
unsigned char second(void) __asm__("_second-one.rattle_main");

__attribute__((noreturn)) void rattle_abort(int kind) {
    (void)kind;
    abort();
}

int main(void) {
    return first() + 4 * second();
}
