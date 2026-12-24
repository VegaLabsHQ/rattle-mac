//! Runs one of the checks here, each of which fails.
//! usage: crash_lines NAME
//!
//! A comment `FAILS NAME` is in the line that the crash of the check with that name has to be traced to. One that says
//! `UNKNOWN NAME` is where MIR has no position, so that only the function can be known.

mod arithmetic;
mod places;

/// What each check gets, so that the compiler can't know that it fails.
pub struct Given {
    /// This is 2.
    pub two: usize,
    /// This has 1, 2 and 3.
    pub all: Vec<u32>,
}

fn main() {
    let count = std::env::args().count();
    let name = std::env::args().nth(1).unwrap_or_default();
    let given = Given { two: count, all: (1..count as u32 + 2).collect() };
    let dialect = crash_dialect::run(&name, given.two, &given.all);
    let run = dialect.or_else(|| arithmetic::run(&name, &given)).or_else(|| places::run(&name, &given));
    match run {
        Some(value) => println!("{name} has not failed: {value}"),
        None => println!("there is no check {name}"),
    }
}
