//! The sources of the runtime. A toolchain only has it compiled for programs on macOS that don't check themselves.

/// The files, by their names. One of them has the `main` of a program.
const SOURCES: [(&str, &str); 6] = [
    ("calls.c", include_str!("../../runtime/calls.c")),
    ("enter.c", include_str!("../../runtime/enter.c")),
    ("pages.c", include_str!("../../runtime/pages.c")),
    ("runtime.h", include_str!("../../runtime/runtime.h")),
    (START, include_str!("../../runtime/start.c")),
    ("threads.c", include_str!("../../runtime/threads.c")),
];

/// The file with `main`.
const START: &str = "start.c";

/// What a program gets.
pub fn for_program() -> Vec<(&'static str, &'static str)> {
    SOURCES.to_vec()
}

/// What a library gets, whose `main` is that of whoever uses it.
pub fn for_library() -> Vec<(&'static str, &'static str)> {
    let is_start = |(name, _): &(&str, &str)| *name == START;
    SOURCES.into_iter().filter(|it| !is_start(it)).collect()
}
