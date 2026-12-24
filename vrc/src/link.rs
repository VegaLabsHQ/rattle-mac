//! Links the objects of a program to an executable, or those of a library to an archive.

use crate::compile::{Failure, said};
use crate::files::{cannot, if_there};
use crate::lock::hidden_beside;
use crate::manifest::{Language, Link};
use crate::modules::{Clang, Objects};
use crate::process;
use crate::store::Run;
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The folder in that of a run where programs are linked, each in one of its own.
const PROGRAM: &str = "program";

/// The folder in that of a run with the objects that the linker makes itself for each, which it does for a release.
const MADE_BY_LINKER: &str = "linked";

/// The file that lists the objects for the linker. No program has this name, since that is the name of a crate.
const LIST: &str = "objects.txt";

/// The object of the runtime that has the `main` of a program.
const START: &str = "start.o";

/// The file that lists the names that whoever uses a library can call.
const EXPORTS: &str = "exports.txt";

/// The file that says what whoever uses a library has to link with it.
const OPTIONS: &str = "options.s";

/// The word before the name of a framework.
const FRAMEWORK: &str = "-framework";

/// What a program is linked with besides its own modules.
pub struct Inputs {
    /// The objects, in order
    pub objects: Vec<PathBuf>,
    /// The words of the command line for all else
    words: Vec<String>,
}

impl Inputs {
    /// Only these objects.
    pub fn of(objects: Vec<PathBuf>) -> Self {
        Inputs {
            objects,
            words: Vec::new(),
        }
    }
}

impl Clang<'_> {
    /// Adds to some inputs what a manifest in this folder has under `link`, for which it compiles the C files.
    ///
    /// # Errors
    ///
    /// If clang refuses a file, or if something can't be read or written.
    pub fn add_foreign(
        &self,
        inputs: &mut Inputs,
        link: &Link,
        folder: &Path,
        run: &Run,
        jobs: NonZeroUsize,
    ) -> Result<(), Failure> {
        const PLACE: &str = "foreign";
        let objects = self.compile_foreign(&link.c, folder, run, PLACE, jobs)?;
        inputs.objects.extend(objects);
        let place = run.make_folder(PLACE);
        let place = place.map_err(|error| cannot("use", run.store(), error))?;
        for (number, path) in link.archives.iter().enumerate() {
            // The program would have the path of each. This one is the same for all worktrees.
            let (path, copy) = (folder.join(path), place.join(format!("{number}.a")));
            fs::copy(&path, &copy).map_err(|error| cannot("read", &path, error))?;
            inputs.objects.push(copy);
        }
        for framework in &link.frameworks {
            inputs.words.extend([FRAMEWORK.into(), framework.clone()]);
        }
        // An archive doesn't say what it is made of.
        let needs = |languages: [Language; 2]| {
            let has_source = link.c.iter().any(|it| languages.contains(&it.language));
            has_source || !link.archives.is_empty()
        };
        if needs([Language::Cpp, Language::ObjectiveCpp]) {
            inputs.words.push("-lc++".into());
        }
        if needs([Language::ObjectiveC, Language::ObjectiveCpp]) {
            inputs.words.push("-lobjc".into());
        }
        Ok(())
    }

    /// Links these objects to a program with this name, and gives the path of the file in the folder of the run. The name is in the
    /// file: the linker signs the program with it, and makes its UUID from it too.
    ///
    /// # Errors
    ///
    /// If the linker refuses the objects or can't be started.
    pub fn link(
        &self,
        name: &str,
        objects: &[PathBuf],
        inputs: &Inputs,
        run: &Run,
        jobs: NonZeroUsize,
    ) -> Result<PathBuf, String> {
        let folder = folder_for(run, PROGRAM, name)?;
        list_objects(&folder, objects.iter().chain(&inputs.objects))?;
        let mut command = self.command(&folder);
        command.args(&self.profile.link);
        self.add_objects(&mut command, name, run, jobs)?;
        command.args(&inputs.words).args(["-o", name]);
        succeed(&mut command, &format!("the linker refused `{name}`"))?;
        let program = folder.join(name);
        let (size, most) = (image_size(&program)?, self.target.code().max_image);
        if size > most {
            return Err(format!(
                "`{name}` needs {size} bytes for its code and variables, and macOS can't start one that needs more than {most}. Memory that is allocated while it runs has no such limit"
            ));
        }
        Ok(program)
    }

    /// Links the objects of a library to one, and gives the path of an archive with it in the folder of the run. Only the names
    /// that the library exports can be seen from outside. So nothing else in it, like the runtime, gets in the way of a function
    /// of whoever uses it.
    ///
    /// # Errors
    ///
    /// If the linker can't have a name, if it refuses the objects, or if it can't be started.
    pub fn archive(
        &self,
        name: &str,
        objects: &Objects,
        inputs: &Inputs,
        run: &Run,
        jobs: NonZeroUsize,
    ) -> Result<PathBuf, String> {
        let folder = folder_for(run, PROGRAM, name)?;
        let is_start = |path: &&PathBuf| path.file_name().is_some_and(|name| name == START);
        let others = inputs.objects.iter().filter(|path| !is_start(path));
        list_objects(&folder, objects.files.iter().chain(others))?;
        let mut lines = String::new();
        for export in &objects.exports {
            // The linker reads some characters in this list as a pattern or a comment.
            let is_plain = |c: char| c.is_ascii_alphanumeric() || "_$.:-".contains(c);
            let symbol = match export.strip_prefix('\u{1}') {
                Some(symbol) => symbol.to_string(),
                None => format!("_{export}"),
            };
            if !symbol.chars().all(is_plain) {
                return Err(format!(
                    "the library `{name}` can't export {export:?}, since the linker can't be told of a name like this"
                ));
            }
            lines.push_str(&symbol);
            lines.push('\n');
        }
        let list = folder.join(EXPORTS);
        fs::write(&list, lines).map_err(|error| cannot("write", &list, error))?;

        let (whole, archive) = (format!("{name}.o"), format!("lib{name}.a"));
        let mut command = self.command(&folder);
        // The others are for the linker, about an executable.
        let is_for_both = |flag: &&String| !flag.starts_with("-Wl,");
        command.args(self.profile.link.iter().filter(is_for_both));
        self.add_objects(&mut command, name, run, jobs)?;
        command.args(["-r", "-nostdlib"]);
        command.arg(format!("-Wl,-exported_symbols_list,{EXPORTS}"));
        if !inputs.words.is_empty() {
            let file = folder.join(OPTIONS);
            let written = fs::write(&file, linker_options(&inputs.words));
            written.map_err(|error| cannot("write", &file, error))?;
            command.arg(OPTIONS);
        }
        succeed(
            command.args(["-o", &whole]),
            &format!("the linker refused `{name}`"),
        )?;

        let mut command = Command::new(&self.tools.libtool);
        command.env_clear().env("TMPDIR", &folder);
        command.env("ZERO_AR_DATE", "1").current_dir(&folder);
        command.args(["-static", "-o", &archive, &whole]);
        succeed(&mut command, &format!("libtool refused `{name}`"))?;
        Ok(folder.join(archive))
    }

    /// Adds the linker to a command, and the objects that are listed in the folder where it works.
    fn add_objects(
        &self,
        command: &mut Command,
        name: &str,
        run: &Run,
        jobs: NonZeroUsize,
    ) -> Result<(), String> {
        command.arg(format!("--ld-path={}", self.tools.ld.display()));
        // This only counts for a release, whose code the linker makes.
        command.arg(format!("-flto-jobs={jobs}"));
        command.arg(format!("-Wl,-filelist,{LIST}"));
        // What is linked says in which objects its debug information is. It has their paths from the folder of the run, and not
        // the times when they were written, so that its bytes are the same wherever and whenever it is built.
        let made = folder_for(run, MADE_BY_LINKER, name)?;
        let mut prefix = run.folder().as_os_str().to_owned();
        prefix.push("/");
        for word in ["-object_path_lto".as_ref(), made.as_os_str()] {
            command.arg("-Xlinker").arg(word);
        }
        for word in ["-oso_prefix".as_ref(), prefix.as_os_str()] {
            command.arg("-Xlinker").arg(word);
        }
        command.env("ZERO_AR_DATE", "1");
        Ok(())
    }

    /// Writes the debug information of the program that this run has linked to a new `.dSYM` folder. It is that of the objects,
    /// which are only there as long as the run is.
    ///
    /// # Errors
    ///
    /// If it can't be collected or written.
    pub fn write_debug_info(&self, program: &Path, run: &Run, folder: &Path) -> Result<(), String> {
        let mut command = Command::new(&self.tools.dsymutil);
        command.env_clear().env("TMPDIR", run.folder());
        command.arg("--oso-prepend-path").arg(run.folder());
        // The folder has the path of the program as it is given here.
        command.current_dir(program.parent().unwrap_or(run.folder()));
        command.arg("-o").arg(folder).args(program.file_name());
        succeed(&mut command, "dsymutil can't collect the debug information")
    }
}

/// Makes the folder of the run that a program with this name has in this place.
fn folder_for(run: &Run, place: &str, name: &str) -> Result<PathBuf, String> {
    let folder = run.make_folder(&format!("{place}/{name}"));
    folder.map_err(|error| cannot("use", run.store(), error))
}

/// Lists objects for the linker. There may be more of them than a command line has room for.
fn list_objects<'a>(
    folder: &Path,
    objects: impl Iterator<Item = &'a PathBuf>,
) -> Result<(), String> {
    let list = folder.join(LIST);
    let mut lines = String::new();
    for object in objects {
        let path = object
            .to_str()
            .ok_or_else(|| cannot("link", object, "it isn't UTF-8"))?;
        lines.push_str(path);
        lines.push('\n');
    }
    fs::write(&list, lines).map_err(|error| cannot("write", &list, error))
}

/// The assembly that gives these words of a command line to whoever links the object that it is in. A framework's name follows the
/// word that says that it is one.
fn linker_options(words: &[String]) -> String {
    let mut text = String::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        text += &format!("\t.linker_option {word:?}");
        if word == FRAMEWORK
            && let Some(name) = words.next()
        {
            text += &format!(", {name:?}");
        }
        text.push('\n');
    }
    text
}

/// How much memory a program takes from its first segment to its last. That is more than its file has, which leaves out the zeros
/// of variables.
fn image_size(program: &Path) -> Result<u64, String> {
    /// The command that places a segment, and the number at the start of a program for 64 bits, in `mach-o/loader.h`
    const SEGMENT: u64 = 0x19;
    const PROGRAM_64: u64 = 0xfeed_facf;
    let bytes = fs::read(program).map_err(|error| cannot("read", program, error))?;
    let number = |at: usize, size: usize| {
        let all = bytes.get(at..at + size)?;
        let digits = all.iter().rev();
        Some(digits.fold(0, |sum, byte| sum << 8 | u64::from(*byte)))
    };
    let segments = || {
        if number(0, 4)? != PROGRAM_64 {
            return None;
        }
        let (mut at, mut found) = (32, Vec::new());
        for _ in 0..number(16, 4)? {
            // The first one only keeps the addresses near zero free.
            if number(at, 4)? == SEGMENT && number(at + 24, 8)? != 0 {
                found.push((number(at + 24, 8)?, number(at + 32, 8)?));
            }
            at += number(at + 4, 4)? as usize;
        }
        let start = found.iter().map(|(start, _)| *start).min()?;
        let end = found.iter().map(|(start, size)| start + size).max()?;
        Some(end - start)
    };
    segments().ok_or_else(|| format!("{} is no program of macOS", program.display()))
}

/// Runs a program that has nothing to say if all is well.
fn succeed(command: &mut Command, problem: &str) -> Result<(), String> {
    let output = process::output(command);
    let output =
        output.map_err(|error| cannot("start", Path::new(command.get_program()), error))?;
    let said = said(&output);
    if output.status.success() && said.is_empty() {
        return Ok(());
    }
    let (status, said) = (output.status, said.trim_end());
    Err(format!("{problem} ({status}):\n{said}"))
}

/// Where the debug information of a program goes, which is where debuggers look for it.
pub fn debug_info_for(output: &Path) -> PathBuf {
    let mut name = output.file_name().unwrap_or_default().to_owned();
    name.push(".dSYM");
    output.with_file_name(name)
}

/// Puts a new program where it is wanted, all at once. One that has the same bytes already stays, since macOS checks each new
/// file for seconds when it is first started. Otherwise the debug information beside it goes, which is that of the earlier one.
///
/// # Errors
///
/// If it can't be written there.
pub fn install(program: &Path, output: &Path) -> Result<(), String> {
    put(program, output).map_err(|error| cannot("write", output, error))
}

fn put(program: &Path, output: &Path) -> io::Result<()> {
    if if_there(fs::read(output))?.is_some_and(|old| fs::read(program).is_ok_and(|new| new == old))
    {
        return Ok(());
    }
    // The store may be on another disk. A build that was killed may have left such a file, and no other build writes it now.
    let partial = hidden_beside(output, "partial");
    if_there(fs::remove_file(&partial))?;
    fs::copy(program, &partial)?;
    if_there(fs::remove_dir_all(debug_info_for(output)))?;
    fs::rename(&partial, output)
}

/// Has a new folder written, and puts it where it is wanted once it is whole. What was there before goes.
///
/// # Errors
///
/// If it can't be written there.
pub fn install_folder(
    output: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let partial = hidden_beside(output, "partial");
    let failed = |error| cannot("write", output, error);
    if_there(fs::remove_dir_all(&partial)).map_err(failed)?;
    write(&partial)?;
    if_there(fs::remove_dir_all(output)).map_err(failed)?;
    fs::rename(&partial, output).map_err(failed)
}
