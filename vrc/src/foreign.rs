//! The C, C++ and Objective-C files that a program is linked with.
//!
//! clang first writes each file with all that it includes, and compiles only what that gave. So the hash of that text stands for
//! the file and for every header, and an edit of any of them compiles again what reads it.

use crate::compile::{Failure, said};
use crate::files::{cannot, hash};
use crate::json::Value;
use crate::manifest::{ForeignSource, Language};
use crate::modules::Clang;
use crate::process;
use crate::report::Report;
use crate::schedule::map;
use crate::store::{Kind, Run};
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Command;
use translate::sha256;

/// Changes when a key of the store has to change that nothing else in it tells apart.
const KEY_FORMAT: &str = "vrc foreign 1";

impl Language {
    /// The extension by which clang knows a file in this language that has nothing left to include.
    fn whole_extension(self) -> &'static str {
        match self {
            Language::C => "i",
            Language::Cpp => "ii",
            Language::ObjectiveC => "mi",
            Language::ObjectiveCpp => "mii",
        }
    }
}

/// Writes files that this program has in it to a folder of the run with this name. Gives the path of that.
///
/// # Errors
///
/// If something can't be written.
pub fn write_parts(parts: &[(&str, &str)], run: &Run, name: &str) -> Result<PathBuf, String> {
    let write = || {
        let folder = run.make_folder(name)?;
        for (path, text) in parts {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap_or(&folder))?;
            fs::write(path, text)?;
        }
        Ok(folder)
    };
    write().map_err(|error: io::Error| cannot("use", run.store(), error))
}

impl Clang<'_> {
    /// Compiles C files that this program has in it, which come with the headers that they include.
    ///
    /// # Errors
    ///
    /// If something can't be compiled, read or written.
    pub fn compile_parts(
        &self,
        parts: &[(&str, &str)],
        run: &Run,
        name: &str,
        jobs: NonZeroUsize,
    ) -> Result<Vec<PathBuf>, Failure> {
        let folder = write_parts(parts, run, name)?;
        let sources = parts.iter().filter(|(path, _)| path.ends_with(".c"));
        let sources = sources.map(|(path, _)| ForeignSource {
            path: path.to_string(),
            language: Language::C,
        });
        self.compile_foreign(&sources.collect::<Vec<_>>(), &folder, run, name, jobs)
    }

    /// Compiles files whose paths are from this folder, and gives their objects in the same order. Those go to the folder of the run
    /// with this name.
    ///
    /// # Errors
    ///
    /// If clang refuses a file, or if something can't be read, written or started.
    pub fn compile_foreign(
        &self,
        sources: &[ForeignSource],
        folder: &Path,
        run: &Run,
        name: &str,
        jobs: NonZeroUsize,
    ) -> Result<Vec<PathBuf>, Failure> {
        let work = run.make_folder(name);
        let work = work.map_err(|error| cannot("use", run.store(), error))?;
        let numbered: Vec<(usize, &ForeignSource)> = sources.iter().enumerate().collect();
        let compile = |(number, source): &(usize, &ForeignSource)| {
            // The object of a release has the name of its file, so that is the same wherever the file is.
            self.compile_source(source, folder, run, &work.join(number.to_string()))
        };
        let (mut objects, mut reports) = (Vec::new(), Vec::new());
        for outcome in map(&numbered, jobs, compile) {
            match outcome {
                Ok(object) => objects.push(object),
                Err(Failure::Program(own)) => reports.extend(own),
                Err(other) => return Err(other),
            }
        }
        if reports.is_empty() {
            Ok(objects)
        } else {
            Err(Failure::Program(reports))
        }
    }

    /// Compiles a file to an object with this path and an extension.
    fn compile_source(
        &self,
        source: &ForeignSource,
        folder: &Path,
        run: &Run,
        output: &Path,
    ) -> Result<PathBuf, Failure> {
        let ForeignSource { path, language } = source;
        let work = output.parent().expect("it is in a folder of the run");
        let [whole, object] =
            [language.whole_extension(), "o"].map(|extension| output.with_extension(extension));
        let mut include = self.command(work);
        // The text has the path as it is written here, which is also what `__FILE__` gives.
        include.current_dir(folder).args(&self.profile.compile);
        include.arg("-E").arg(path).arg("-o").arg(&whole);
        let mut warnings = self.run_on(path, &mut include)?;

        let failed = |error| cannot("use", run.store(), error);
        let key = self.key_of_source(&whole)?;
        let files = [object.as_path()];
        let found = run.find(Kind::Objects, &key, &files).map_err(failed)?;
        if found.is_none() {
            let mut compile = self.command(work);
            // A path from another folder would be in the object of a release.
            compile.args(&self.profile.compile).arg("-c");
            compile.args(whole.file_name()).arg("-o").arg(&object);
            warnings += &self.run_on(path, &mut compile)?;
        }
        if !warnings.is_empty() {
            // If the object were stored, nobody would see again what clang said about the file.
            eprint!("{warnings}");
        } else if found.is_none() {
            run.put(Kind::Objects, &key, &files).map_err(failed)?;
        }
        Ok(object)
    }

    /// The hash of all that decides the object of a file with nothing left to include. Its name does too, as that of a module.
    fn key_of_source(&self, whole: &Path) -> Result<String, String> {
        let text = hash(whole).map_err(|error| cannot("read", whole, error))?;
        let name = whole.file_name().unwrap_or_default().to_string_lossy();
        let system = self.system();
        let first = [KEY_FORMAT, &self.tools.hash, &system, &name, &text];
        let flags = self.profile.compile.iter().map(String::as_str);
        let all = first.into_iter().chain(flags);
        let all = all.map(|text| Value::Text(text.to_string())).collect();
        Ok(sha256::hex(Value::List(all).to_string().as_bytes()))
    }

    /// Runs clang for a file, and gives what it warns of.
    fn run_on(&self, path: &str, command: &mut Command) -> Result<String, Failure> {
        let output = process::output(command);
        let output = output.map_err(|error| cannot("start", &self.tools.clang, error))?;
        let said = said(&output);
        if output.status.success() {
            return Ok(said);
        }
        let (status, said) = (output.status, said.trim_end());
        let problem = format!("clang refused `{path}` ({status}):\n{said}");
        Err(Failure::Program(vec![Report::plain(None, problem)]))
    }
}
