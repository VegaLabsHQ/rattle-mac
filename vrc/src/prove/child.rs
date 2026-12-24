//! Runs a program that never outlives this one.

use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use vrc::process;

/// Reads the number of a group of processes, waits for the end of its input, and then kills them.
const WATCH: &str = r#"read -r group; read -r _; [ -z "$group" ] || kill -KILL -- "-$group""#;

/// Runs a program to its end, and gives what it wrote. If this process ends before that, in whatever way, the program is killed
/// with all that it has started. Otherwise a compiler would go on with gigabytes of memory, though the lock for that is free
/// again, and would write into a folder that the next run uses.
pub fn output_of(command: &mut Command) -> io::Result<Output> {
    let mut watch = Command::new("/bin/sh");
    watch.args(["-c", WATCH]).env_clear().process_group(0);
    watch
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut watcher = process::start(&mut watch)?;
    // Only this process can write there. So the system ends that input when this process is gone.
    let mut input = watcher.stdin.take().expect("it is piped");
    let output = start(command, &mut input).and_then(Child::wait_with_output);
    // It must be gone before its input ends.
    watcher.kill()?;
    watcher.wait()?;
    drop(input);
    output
}

/// Starts the program in a group of its own, and tells the watcher which one that is.
fn start(command: &mut Command, watcher: &mut ChildStdin) -> io::Result<Child> {
    command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = process::start(command)?;
    if let Err(error) = writeln!(watcher, "{}", child.id()) {
        child.kill()?;
        child.wait()?;
        return Err(error);
    }
    Ok(child)
}
