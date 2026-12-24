// The twin of `tests/ffi/probes/probes.c`. Bazel compiles that file without optimization. With it, clang sees that `use_stack`
// needs only one byte of each of its pages, and gives it frames of 32 bytes, so a test that has C fill a stack fills nothing. The
// judge puts the official file beside this one.

#pragma clang optimize off

#include "probes.c"
