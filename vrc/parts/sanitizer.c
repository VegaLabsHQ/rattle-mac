// What the sanitizers do in a program that `vrc` has built, unless ASAN_OPTIONS or TSAN_OPTIONS say otherwise.
//
//   symbolize      To name the functions of a report, they would start `atos -p`, which waits forever in a session without a
//                  screen. `vrc run` names them.
//   handle_*       The runtime has handlers of its own for these signals, which only know of stacks that overflow. A
//                  sanitizer says where the program was, and what it did there.
//   allocator_*    A program copes with an allocation that fails, so that is no mistake of its own.
//   abort_*        A report has all that macOS would write into a crash report.
//   exitcode       No other way to end gives this one. It is what TSan has anyway.

#define OPTIONS "symbolize=0:handle_segv=2:handle_sigbus=2:allocator_may_return_null=1:abort_on_error=0:exitcode=66"

// Only the sanitizer's own library calls these, so a release would lose them otherwise.
__attribute__((used)) const char *__asan_default_options(void) { return OPTIONS; }
__attribute__((used)) const char *__tsan_default_options(void) { return OPTIONS; }
