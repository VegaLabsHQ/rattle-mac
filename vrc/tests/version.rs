//! `vrc` itself: its version, by which a release can refuse a build that is only for comparison, and what it needs to start.

mod support;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::Command;
use support::{crate_value, errors_of, folder, manifest, write};

#[test]
fn the_version_tells_of_weak_atomics() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vrc"));
    let output = command.arg("--version").output().unwrap();
    let variant = if cfg!(feature = "weak-atomics") {
        " weak-atomics"
    } else {
        ""
    };
    let expected = format!("vrc {}{variant}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    assert!(output.status.success());
}

#[test]
fn an_argument_that_is_not_text() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vrc"));
    let output = command.arg(OsStr::from_bytes(b"run\xff")).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(said, "vrc: an argument isn't UTF-8\n");
}

#[test]
fn a_program_that_is_in_no_toolchain_says_so() {
    let file = folder("version-alone").join("vrc.json");
    write(
        &file,
        manifest("app", &[crate_value("app", &["core"], &[])]),
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_vrc"));
    let output = command
        .args(["check", "--manifest"])
        .arg(file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = errors_of(&output);
    assert!(said.starts_with("error: there is no "), "{said}");
    assert!(said.contains("run: node chain/patched.ts"), "{said}");
}
