//! Functions of C that take any number of arguments. All but the named ones go on the stack.

use crate::Variadics;
use crate::types::{Known, refused};

/// Some that C's own headers declare, besides those that print and scan.
const KNOWN: [&str; 4] = ["fcntl", "ioctl", "open", "openat"];

/// The name that a symbol has in C. The system has several versions of some functions, whose symbols differ only
/// after a `$`. A symbol that starts with a 1 is written as the linker has it, with an underscore first.
fn name_in_c(symbol: &str) -> &str {
    let name = symbol.strip_prefix("\u{1}_").unwrap_or(symbol);
    name.split('$').next().unwrap_or(name)
}

/// Whether a function with this name surely takes any number of arguments. Those that print or scan do, unless their
/// name has a `v` for the list that they take instead.
fn is_known(name: &str) -> bool {
    let plain = ["_l", "_chk"]
        .iter()
        .fold(name, |name, end| name.strip_suffix(end).unwrap_or(name));
    let last = plain.rsplit('_').next().unwrap_or(plain);
    let is_formatted = last.ends_with("printf") || last.ends_with("scanf");
    KNOWN.contains(&name) || is_formatted && !last.starts_with('v')
}

/// How many arguments the function with this symbol has before the others, if it takes any number of them.
pub(crate) fn named_arguments(symbol: &str, all: &Variadics) -> Known<Option<usize>> {
    let name = name_in_c(symbol);
    match all.get(name) {
        Some(count) => Ok(Some(*count)),
        None if is_known(name) => refused(format!(
            "`{name}` takes any number of arguments, but it isn't given how many of them have names"
        )),
        None => Ok(None),
    }
}
