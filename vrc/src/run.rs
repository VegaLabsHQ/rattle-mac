//! `vrc run`: builds a program and becomes it.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode};
use vrc::files::cannot;
use vrc::sanitize;
use vrc::testing::shell_status;

/// What the command says about itself.
pub const USAGE: &str = "\
run     build a program and run it, with the options of `build`
  -- WORD...       the arguments of the program";

/// Runs the command with the arguments after its name. Those after `--` are for the program. It takes the place of this
/// process, so whoever started this sees how it ends as it is, whether that is an exit code or a signal.
pub fn run(arguments: &[String]) -> ExitCode {
    let (request, rest) = match crate::build::Request::read(arguments, true) {
        Ok(read) => read,
        Err(problem) => return crate::refuse(&format!("vrc run: {problem}")),
    };
    match request.manifest() {
        Ok(manifest) if crate::build::is_library(&manifest) => {
            let name = manifest.program;
            return crate::refuse(&format!(
                "vrc run: `{name}` is a library, which has no main"
            ));
        }
        // The build says what is wrong with it.
        Ok(_) | Err(_) => {}
    }
    match request.build() {
        Ok(program) if request.sanitizer.is_some() => watch(&program, &rest),
        Ok(program) => {
            // This only comes back if the program can't be started.
            let error = Command::new(&program).args(rest).exec();
            crate::refuse(&format!("vrc run: {}", cannot("start", &program, error)))
        }
        Err(failure) => crate::fail(&failure, request.common.is_json),
    }
}

/// Runs a program that checks itself. This process stays, to name the functions in what the program says.
fn watch(program: &Path, arguments: &[String]) -> ExitCode {
    match sanitize::watch(program, arguments) {
        Ok(status) => ExitCode::from(shell_status(status)),
        Err(problem) => crate::refuse(&format!("vrc run: {problem}")),
    }
}
