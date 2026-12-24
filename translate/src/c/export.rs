//! The functions that C calls by names of their own.

use crate::mir::ItemId;
use crate::types::Program;
use std::collections::BTreeMap;

/// The functions of macOS that the runtime calls, one in each line. `node runtime/needs.ts` writes the list, and a
/// test of the runtime compares it.
const NEEDED: &str = include_str!("needs.txt");

/// Functions that LLVM calls where no code names them.
const CALLED_BY_LLVM: [&str; 15] = [
    "__divti3",
    "__modti3",
    "__udivti3",
    "__umodti3",
    "_tlv_bootstrap",
    "bcmp",
    "bzero",
    "fmod",
    "fmodf",
    "memcmp",
    "memcpy",
    "memmove",
    "memset",
    "memset_pattern16",
    "strlen",
];

/// Why C can't call a function of the program by this name, if it can't.
fn problem_with(name: &str, is_library: bool) -> Option<String> {
    // A name that starts with a 1 is written as the linker has it, with an underscore first.
    let plain = name.strip_prefix("\u{1}_").unwrap_or(name);
    if plain.is_empty() || plain.contains('\0') || plain.starts_with("llvm.") {
        return Some(format!("C can't have a function with the name {name:?}"));
    }
    // The program's own function would be called in place of macOS's, also by the runtime.
    let mut needed = NEEDED.lines().chain(CALLED_BY_LLVM);
    let is_own = plain.starts_with("rattle_") || plain == "main" && !is_library;
    (is_own || needed.any(|own| own == plain)).then(|| {
        format!("it can't be exported as `{plain}`, since the runtime needs the function that has this name")
    })
}

/// Fails if C can't tell the program's functions apart by their names, or can't call one by its name.
pub(crate) fn check(program: &Program, is_library: bool) -> Result<(), Vec<String>> {
    let mut by_name: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut problems = Vec::new();
    let exports: Vec<(ItemId, &str)> = program.border.exports().collect();
    if is_library && exports.is_empty() {
        problems.push("the library exports no function that C could call".into());
    }
    for (id, name) in exports {
        let path = program.name(id);
        if let Some(problem) = problem_with(name, is_library) {
            problems.push(format!("in `{path}`: {problem}"));
        }
        by_name.entry(name).or_default().push(path);
    }
    for (name, mut paths) in by_name {
        if paths.len() > 1 {
            paths.sort();
            let paths = paths.join("` and `");
            problems.push(format!("`{paths}` are all exported as `{name}`"));
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    // The records come in another order each time.
    problems.sort();
    Err(problems)
}
