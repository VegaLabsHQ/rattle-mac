//! Starts other programs, which several threads may do at once.

use std::io;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

/// Is held while a program starts.
static STARTING: Mutex<()> = Mutex::new(());

/// Starts a program. All of `vrc` has to use this, and not the functions of `Command`.
///
/// A program inherits every file that isn't marked otherwise. macOS can't mark a pipe as it makes one, so the standard library
/// does that right after. A program that another thread starts between the two holds the pipe open too, and whoever reads the
/// pipe then waits until that program has ended as well.
///
/// # Errors
///
/// If it can't be started.
pub fn start(command: &mut Command) -> io::Result<Child> {
    let _alone = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    command.spawn()
}

/// Runs a program without input to its end, and gives what it wrote.
///
/// # Errors
///
/// If it can't be started, or if what it writes can't be read.
pub fn output(command: &mut Command) -> io::Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    start(command)?.wait_with_output()
}
