//! The contracts of foreign functions that a verdict takes as axioms.
//!
//! Nothing checks them, and one that is false voids the whole verdict. So the list that the compiler gives has to be the one in
//! a file beside the manifest, which someone has read and committed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use vrc::compile::{Failure, said};
use vrc::files::{cannot, if_there};
use vrc::process;
use vrc::report::Report;

/// The file beside the manifest with the list that someone has read.
pub const FILE: &str = "axioms.txt";

/// The end of the name of the list that the compiler writes beside a verdict. `axioms_beside` in `compiler/cli/src/disk.rt` has it.
pub const BESIDE: &str = "axioms";

/// The list of a verdict that needs none.
const NONE: &str = "/dev/null";

/// Refuses the name of an axiom of the logic, which the compiler takes by the same option. The theorems are proved without any.
pub fn check(axioms: &[String]) -> Result<(), String> {
    match axioms.iter().find(|path| path.contains('.')) {
        Some(path) => Err(format!(
            "`axioms` has `{path}`, which is an axiom of the logic. It takes only a crate, `MODULE::*` or a function that is foreign"
        )),
        None => Ok(()),
    }
}

/// The list of a verdict, if it has one, and the file that says what it should be.
pub struct Lists<'a> {
    pub program: &'a str,
    /// The folder of the manifest
    pub folder: &'a Path,
    pub of_verdict: Option<PathBuf>,
}

impl Lists<'_> {
    /// Gives the names of the functions whose contracts the verdict takes. Fails with the lines that differ if the file has
    /// another list.
    pub fn compare(&self) -> Result<Vec<String>, Failure> {
        let (own, found) = self.read()?;
        if own == found {
            return Ok(names_in(&found));
        }
        let mut command = Command::new("/usr/bin/diff");
        // Without the file, all lines are new.
        command.current_dir(self.folder).arg("-uN");
        command.args(["--label", FILE, "--label", "what this verdict takes"]);
        let command = command.arg(FILE).arg(self.found());
        let output = process::output(command);
        let output = output.map_err(|error| cannot("compare", &self.folder.join(FILE), error))?;
        let problem = format!(
            "this verdict takes other axioms than {FILE} has, so it doesn't count:\n{}\nnote: nothing checks an axiom, and a false one \
             voids the verdict. If each of them is true, write them to the file with `--accept`, and commit it",
            said(&output).trim_end()
        );
        Err(Failure::Program(vec![Report::plain(
            Some(self.program),
            problem,
        )]))
    }

    /// Writes the list of the verdict to the file. This is no success, since nobody has read the list yet.
    pub fn accept(&self) -> Result<Failure, String> {
        let (own, found) = self.read()?;
        let file = self.folder.join(FILE);
        let done = if own == found {
            "had the axioms of this verdict before"
        } else if found.is_empty() {
            fs::remove_file(&file).map_err(|error| cannot("remove", &file, error))?;
            "is gone, since this verdict takes no axioms"
        } else {
            fs::write(&file, found).map_err(|error| cannot("write", &file, error))?;
            "has the axioms of this verdict now. Read each of them, since nothing checks them, and commit the file"
        };
        Ok(Failure::Other(format!(
            "{} {done}. `--accept` never counts as a proof, so run this again without it",
            file.display()
        )))
    }

    /// What the file has, and what the verdict has.
    fn read(&self) -> Result<(String, String), String> {
        let read = |path: &Path| {
            let text = if_there(fs::read_to_string(path));
            text.map_err(|error| cannot("read", path, error))
        };
        let own = read(&self.folder.join(FILE))?.unwrap_or_default();
        let found = self.found();
        let list = read(found)?.ok_or_else(|| cannot("read", found, "it is gone"))?;
        Ok((own, list))
    }

    fn found(&self) -> &Path {
        self.of_verdict.as_deref().unwrap_or(Path::new(NONE))
    }
}

/// The names of the functions in a list. `describe` in `compiler/cli/rattle/src/axioms.rt` writes it, and indents all else.
fn names_in(list: &str) -> Vec<String> {
    let names = list.lines().filter_map(|line| {
        let (name, _) = line
            .strip_prefix("axiom ")?
            .split_once(", of the symbol ")?;
        Some(name.to_string())
    });
    names.collect()
}
