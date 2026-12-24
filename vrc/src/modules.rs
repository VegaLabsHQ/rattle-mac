//! From MIR to objects: translates a whole program, and has clang compile the modules that aren't in the store.

use crate::compile::{Failure, said};
use crate::files::cannot;
use crate::json::{self, Value};
use crate::manifest::{SystemVersion, Target};
use crate::pins::AppleTools;
use crate::process;
use crate::profile::Profile;
use crate::report::Report;
use crate::schedule::{Task, run_tasks};
use crate::store::{Kind, Run};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use translate::modules::Module;
use translate::{Sanitizer, Sources, Variadics, sha256};

/// Changes when a key of the store has to change that nothing else in it tells apart.
const KEY_FORMAT: &str = "vrc module 1";

/// The functions of macOS that take any number of arguments, with how many of those have names. `judge/csig/variadic.ts` reads
/// them from the SDK.
const VARIADICS: &str = include_str!("../config/variadic.json");

/// Apple's tools, as a program uses them.
pub struct Clang<'a> {
    /// The tools
    pub tools: &'a AppleTools,
    /// The flags for what the program is built for
    pub profile: Profile,
    /// The kind of computer that the program runs on. The tools have the SDK for it.
    pub target: Target,
    /// The oldest system that the program runs on
    pub minimum_system: SystemVersion,
    /// What the program checks while it runs. The profile has the flags for that.
    pub sanitizer: Option<Sanitizer>,
    /// Whether each function keeps its frame until all that it calls has returned
    pub keeps_frames: bool,
}

/// The objects of a program.
pub struct Objects {
    /// Their files, in the order of the modules' names
    pub files: Vec<PathBuf>,
    /// The names by which C can call functions of the program, in order
    pub exports: Vec<String>,
    /// How many of them were not in the store
    pub compiled: usize,
    /// How long it took to translate the program and to look for the objects
    pub translating: Duration,
    /// How long it took to compile the others
    pub compiling: Duration,
}

/// A module to compile.
struct Missing {
    name: String,
    key: String,
    bytes: usize,
}

impl Clang<'_> {
    /// A command that has nothing of the user's environment, which can change what clang does. It works in a folder of the run.
    pub(crate) fn command(&self, folder: &Path) -> Command {
        let mut command = Command::new(&self.tools.clang);
        command
            .env_clear()
            .env("TMPDIR", folder)
            .current_dir(folder);
        command.arg("-isysroot").arg(&self.tools.sdk);
        command.arg(self.system());
        command
    }

    /// The flag that says what the program runs on.
    pub(crate) fn system(&self) -> String {
        let oldest = self.minimum_system;
        match self.target {
            Target::Aarch64Macos => format!("-mmacosx-version-min={oldest}"),
            Target::Aarch64Ios => format!("--target=arm64-apple-ios{oldest}"),
            Target::Aarch64IosSimulator => format!("--target=arm64-apple-ios{oldest}-simulator"),
        }
    }

    /// The hash of all that decides the object of a module. Its name does too, since the object of a release has it.
    fn key(&self, module: &Module) -> String {
        let system = self.system();
        let first = [
            KEY_FORMAT,
            &self.tools.hash,
            &system,
            &module.name,
            &module.key,
        ];
        let flags = self.profile.compile.iter().map(String::as_str);
        let all = first
            .into_iter()
            .chain(flags)
            .map(|text| Value::Text(text.to_string()));
        sha256::hex(Value::List(all.collect()).to_string().as_bytes())
    }

    /// Makes the objects of the program whose `main` is in this crate, or of a library, from the MIR of all its crates.
    ///
    /// # Errors
    ///
    /// If something in the program can't be translated, or if a module can't be compiled, read or written.
    pub fn compile(
        &self,
        crate_name: &str,
        is_library: bool,
        bodies: &[PathBuf],
        run: &Run,
        jobs: NonZeroUsize,
    ) -> Result<Objects, Failure> {
        let start = Instant::now();
        let failed = |error| cannot("use", run.store(), error);
        let folder = run.make_folder(&format!("objects/{crate_name}"));
        let folder = folder.map_err(failed)?;
        let object = |name: &str| folder.join(format!("{name}.o"));
        let (names, missing) = (Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let take = |module: Module| {
            let key = self.key(&module);
            let found = run
                .find(Kind::Objects, &key, &[&object(&module.name)])
                .map_err(failed)?;
            if found.is_none() {
                let path = folder.join(source_of(&module.name));
                fs::write(&path, &module.text).map_err(|error| cannot("write", &path, error))?;
                let (name, bytes) = (module.name.clone(), module.text.len());
                add(&missing, Missing { name, key, bytes });
            }
            add(&names, module.name);
            Ok(())
        };
        let sources = Sources {
            target: self.target.code(),
            crate_name,
            is_library,
            paths: bodies,
            variadics: &variadics(),
            has_debug_info: true,
            sanitizer: self.sanitizer,
            keeps_frames: self.keeps_frames,
        };
        let exports = translate::translate(sources, jobs, take).map_err(|problems| {
            let report = |problem| Report::plain(None, problem);
            Failure::Program(problems.into_iter().map(report).collect())
        })?;
        let translated = Instant::now();

        let missing = missing.into_inner().unwrap_or_else(PoisonError::into_inner);
        let task = |module: &Missing| Task {
            waits_for: Vec::new(),
            weight: module.bytes as u64,
        };
        let tasks: Vec<Task> = missing.iter().map(task).collect();
        let outcomes = run_tasks(&tasks, jobs, |number, _| {
            let Missing { name, key, .. } = &missing[number];
            self.compile_module(name, &folder)?;
            let stored = run.put(Kind::Objects, key, &[&object(name)]);
            stored.map_err(failed)
        });
        let outcomes = outcomes.into_iter().flatten();
        outcomes.collect::<Result<Vec<_>, String>>()?;

        let mut names = names.into_inner().unwrap_or_else(PoisonError::into_inner);
        names.sort_unstable();
        Ok(Objects {
            files: names.iter().map(|name| object(name)).collect(),
            exports,
            compiled: missing.len(),
            translating: translated - start,
            compiling: translated.elapsed(),
        })
    }

    /// Compiles a module to an object beside it.
    fn compile_module(&self, name: &str, folder: &Path) -> Result<(), String> {
        let mut command = self.command(folder);
        // The paths of these files are in no object, so that the same module gives the same one everywhere.
        command
            .args(&self.profile.compile)
            .arg("-c")
            .arg(source_of(name));
        let output = process::output(&mut command);
        let output = output.map_err(|error| cannot("start", &self.tools.clang, error))?;
        let said = said(&output);
        // A warning is about what `translate` wrote, which is never right to pass over.
        if output.status.success() && said.is_empty() {
            return Ok(());
        }
        Err(format!(
            "clang refused the module {name} ({}):\n{}",
            output.status,
            said.trim_end()
        ))
    }
}

fn variadics() -> Variadics {
    let file = json::parse(VARIADICS).expect("a test reads the list");
    let Some(Value::Object(functions)) = file.get("functions") else {
        panic!("variadic.json has no functions");
    };
    let count = |(name, count): &(String, Value)| match count {
        Value::Number(count) => (name.clone(), *count as usize),
        other => panic!("variadic.json has {other} for `{name}`"),
    };
    functions.iter().map(count).collect()
}

/// The name of the file with a module's text.
fn source_of(name: &str) -> String {
    format!("{name}.ll")
}

fn add<T>(list: &Mutex<Vec<T>>, item: T) {
    list.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(item);
}
