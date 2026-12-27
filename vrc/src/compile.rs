//! The front end: has the official compiler check the crates of a program, and write what others need of each and its MIR.
//!
//! Each step is stored by the hash of all that it reads. A crate waits only for the interfaces of those that it uses, and what
//! counts of them are their bytes. So after an edit inside a function, no other crate is compiled again.
//!
//! A crate whose tests are wanted is compiled with them, and so are the official programs that call them (`bazel/harness`).

use crate::files::{cannot, hash};
use crate::json::Value;
use crate::manifest::{Crate, STANDARD_LIBRARY, Target};
use crate::process;
use crate::report::Report;
use crate::schedule::{Task, map, run_tasks};
use crate::sources::{self, Sources};
use crate::store::{Kind, Run};
use crate::toolchain::{Hashed, Interfaces, Toolchain};
use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use translate::sha256;

/// Changes when a key of the store has to change that nothing else in it tells apart.
const KEY_FORMAT: &str = "vrc crate 1";

/// How often the crates are compiled in all if someone keeps changing their sources.
const MOST_ATTEMPTS: usize = 3;

/// Why a command could not do what it was asked.
#[derive(Debug)]
pub enum Failure {
    /// The program is wrong, in each of these ways.
    Program(Vec<Report>),
    /// Anything else
    Other(String),
}

impl From<String> for Failure {
    fn from(problem: String) -> Self {
        Failure::Other(problem)
    }
}

/// The crates to compile, and what with.
pub struct FrontEnd<'a> {
    /// The compiler, and the library that the crates use
    pub toolchain: &'a Toolchain,
    /// Has the folder for the outputs, and the store
    pub run: &'a Run,
    /// The folder of the manifest, from which the paths of the sources are
    pub folder: &'a Path,
    /// What a `cfg` of a `.rs` file asks about
    pub target: Target,
    /// The crates, each after those that it depends on
    pub crates: &'a [Crate],
    /// What calls the tests of the last crate, if they are wanted
    pub harness: Option<&'a Harness>,
    /// What this build writes itself, by the paths that the system has for it
    pub outputs: &'a [PathBuf],
    /// How many threads and processes work at once
    pub jobs: NonZeroUsize,
}

/// The official programs that call the tests of a crate.
pub struct Harness {
    /// The folder from which the paths of their root modules are
    pub folder: PathBuf,
    /// The one that calls the tests without `io` clauses
    pub plain: Crate,
    /// The one that calls the others
    pub with_io: Crate,
}

/// What came of it.
pub struct Compiled {
    /// The files with the MIR of the crates, in their order
    pub bodies: Vec<PathBuf>,
    /// The files that say what MIR leaves out of the functions of each, in the same order (`translate::file::references`)
    pub references: Vec<PathBuf>,
    /// What each of the crates is to those that use it
    pub interfaces: Vec<Interfaces>,
    /// What came of the harness, if there is one
    pub tests: Option<Tests>,
    /// How many steps there are
    pub steps: usize,
    /// How many of them were not in the store
    pub run: usize,
}

impl Compiled {
    /// All that `translate` reads of the crates
    pub fn files(&self) -> Vec<PathBuf> {
        [self.bodies.as_slice(), &self.references].concat()
    }
}

/// The tests of a crate, and what calls them.
pub struct Tests {
    /// The file with a line for each
    pub list: PathBuf,
    /// The file with the MIR of [`Harness::plain`]
    pub plain: PathBuf,
    /// That of [`Harness::with_io`], if there is a test for it
    pub with_io: Option<PathBuf>,
}

/// What the compiler does for a crate. No step waits for another one of its crate.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Writes what the crate is to those that use it
    Interfaces,
    /// Checks the functions too, and writes their MIR
    Bodies,
    /// Lists the tests, and checks that no other item changes with them
    TestList,
}

/// Why a crate is compiled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// It is a part of the program.
    Part,
    /// So it is, and its tests are wanted.
    Tested,
    /// It calls those of them that have no `io` clause.
    Plain,
    /// It calls the others. If there is none, the file with its MIR is empty.
    WithIo,
}

/// A crate to compile.
struct Unit<'a> {
    own: &'a Crate,
    purpose: Purpose,
    /// The folder from which the paths of its sources are
    folder: &'a Path,
    sources: Sources,
}

/// A word of a command line for the compiler. The key of a step is made of all of them.
enum Word {
    Text(String),
    /// A file that it reads, of which only the bytes count
    Read(Hashed),
    /// A file that it writes, whose path doesn't count
    Write(PathBuf),
}

/// Why a step has written nothing that counts.
enum Problem {
    /// The crate is wrong, or the compiler is.
    Refused(Report),
    /// Something wrote to the sources while they were compiled. Nobody knows what the compiler has read.
    Outdated,
    /// Something else went wrong.
    Other(String),
}

impl From<String> for Problem {
    fn from(problem: String) -> Self {
        Problem::Other(problem)
    }
}

/// One try to compile all crates, from the sources that were read before.
struct Attempt<'a> {
    front_end: &'a FrontEnd<'a>,
    units: Vec<Unit<'a>>,
    number_of: BTreeMap<&'a str, usize>,
    /// The interfaces of each crate, once they are there
    made: Vec<OnceLock<Interfaces>>,
    /// How many steps weren't in the store
    run: AtomicUsize,
}

impl FrontEnd<'_> {
    /// Compiles all crates. If one is wrong, those that don't need it are compiled too, and this tells of all that is wrong.
    ///
    /// # Errors
    ///
    /// If a crate is wrong, if its sources change again and again, or if something can't be read or written.
    pub fn compile(&self) -> Result<Compiled, Failure> {
        let mut attempts = 1;
        loop {
            let units = self.read_units()?;
            let names = units.iter().map(|unit| unit.own.name.as_str());
            let attempt = Attempt {
                front_end: self,
                number_of: names.zip(0..).collect(),
                made: units.iter().map(|_| OnceLock::new()).collect(),
                units,
                run: AtomicUsize::new(0),
            };
            match attempt.compile()? {
                Ok(compiled) => return Ok(compiled),
                Err(name) if attempts == MOST_ATTEMPTS => {
                    let problem = format!(
                        "its files changed each of the {attempts} times that it was compiled"
                    );
                    return Err(Failure::Program(vec![Report::plain(Some(name), problem)]));
                }
                Err(_) => attempts += 1,
            }
        }
    }

    /// Reads the sources of all crates.
    fn read_units(&self) -> Result<Vec<Unit<'_>>, Failure> {
        let part = |own| (own, Purpose::Part, self.folder);
        let mut wanted: Vec<(&Crate, Purpose, &Path)> = self.crates.iter().map(part).collect();
        if let Some(harness) = self.harness {
            let (_, purpose, _) = wanted.last_mut().expect("the tests are of a crate");
            *purpose = Purpose::Tested;
            for (own, purpose) in [
                (&harness.plain, Purpose::Plain),
                (&harness.with_io, Purpose::WithIo),
            ] {
                wanted.push((own, purpose, &harness.folder));
            }
        }
        let read = |(own, _, folder): &(&Crate, Purpose, &Path)| {
            let sources = sources::read(folder, &own.root, self.outputs);
            sources.map_err(|problem| Report::plain(Some(&own.name), problem))
        };
        let (mut units, mut reports) = (Vec::new(), Vec::new());
        let all = map(&wanted, self.jobs, read);
        for ((own, purpose, folder), sources) in wanted.into_iter().zip(all) {
            match sources {
                Ok(sources) => units.push(Unit {
                    own,
                    purpose,
                    folder,
                    sources,
                }),
                Err(report) => reports.push(report),
            }
        }
        if reports.is_empty() {
            Ok(units)
        } else {
            Err(Failure::Program(reports))
        }
    }
}

impl Attempt<'_> {
    /// Runs all steps. Gives the name of a crate if its sources have changed meanwhile.
    fn compile(&self) -> Result<Result<Compiled, &str>, Failure> {
        let jobs = self.front_end.jobs;
        let steps = self.steps();
        let results = run_tasks(&self.tasks(&steps), jobs, |number, able| {
            let (own, step) = steps[number];
            // The steps that can run now share the threads.
            let threads = jobs.get().div_ceil(able.min(jobs.get()));
            let files = self.find_or_run(step, &self.units[own], threads)?;
            if step == Step::Interfaces
                && let [interface, layouts] = files.as_slice()
            {
                let (interface, layouts) = (interface.clone(), layouts.clone());
                let is_first = self.made[own]
                    .set(Interfaces { interface, layouts })
                    .is_ok();
                assert!(is_first, "each step runs once");
            }
            Ok(files)
        });

        let (mut bodies, mut references) = (Vec::new(), Vec::new());
        let (mut list, mut plain, mut with_io) = (None, None, None);
        let (mut reports, mut outdated) = (Vec::new(), None);
        for (&(own, step), result) in steps.iter().zip(results) {
            let Unit { own, purpose, .. } = &self.units[own];
            match result {
                // It waited for one that has failed.
                None => {}
                Some(Ok(files)) => {
                    let mut paths = files.into_iter().map(|it| it.path);
                    let path = paths.next();
                    match (step, purpose) {
                        // Those are in `made`.
                        (Step::Interfaces, _) => {}
                        (Step::Bodies, Purpose::Part | Purpose::Tested) => {
                            bodies.extend(path);
                            references.extend(paths);
                        }
                        (Step::Bodies, Purpose::Plain) => plain = path,
                        (Step::Bodies, Purpose::WithIo) => with_io = path,
                        (Step::TestList, _) => list = path,
                    }
                }
                Some(Err(Problem::Outdated)) => outdated = Some(own.name.as_str()),
                Some(Err(Problem::Other(problem))) => {
                    return Err(Failure::Other(format!("crate `{}`: {problem}", own.name)));
                }
                Some(Err(Problem::Refused(report))) => {
                    let of_same = |other: &mut Report| other.crate_name == report.crate_name;
                    let before = reports.pop_if(of_same);
                    // All steps find what is wrong outside the functions, and `Bodies` finds the rest too.
                    reports.push(match before {
                        Some(before) if step == Step::TestList => before,
                        _ => report,
                    });
                }
            }
        }
        if let Some(name) = outdated {
            // What else is wrong may be so only in the old sources.
            return Ok(Err(name));
        }
        if !reports.is_empty() {
            return Err(Failure::Program(reports));
        }

        let tests = match (list, plain, with_io) {
            (Some(list), Some(plain), Some(with_io)) => {
                let size = fs::metadata(&with_io).map(|file| file.len());
                let size = size.map_err(|error| cannot("read", &with_io, error))?;
                Some(Tests {
                    list,
                    plain,
                    with_io: (size > 0).then_some(with_io),
                })
            }
            _ => None,
        };
        // The harness is after the crates, and nobody uses that.
        let of_crates = self.made.iter().take(self.front_end.crates.len());
        let interfaces = of_crates.map(|it| it.get().cloned());
        Ok(Ok(Compiled {
            bodies,
            references,
            interfaces: interfaces
                .collect::<Option<_>>()
                .expect("each step has run"),
            tests,
            steps: steps.len(),
            run: self.run.load(Ordering::Relaxed),
        }))
    }

    /// What a crate that another one uses is to that.
    fn interfaces_of(&self, name: &str) -> &Interfaces {
        match self.number_of.get(name) {
            Some(&number) => self.made[number]
                .get()
                .expect("the step has waited for this one"),
            None => &self.front_end.toolchain.library[name],
        }
    }

    /// The steps for all crates, in the order of those.
    fn steps(&self) -> Vec<(usize, Step)> {
        let steps_of = |(number, unit): (usize, &Unit)| {
            let steps: &[Step] = match unit.purpose {
                Purpose::Part => &[Step::Interfaces, Step::Bodies],
                Purpose::Tested => &[Step::Interfaces, Step::Bodies, Step::TestList],
                Purpose::Plain | Purpose::WithIo => &[Step::Bodies],
            };
            steps.iter().map(move |step| (number, *step))
        };
        self.units.iter().enumerate().flat_map(steps_of).collect()
    }

    /// What each step waits for, which is the interfaces of the crates that its own depends on.
    fn tasks(&self, steps: &[(usize, Step)]) -> Vec<Task> {
        let writes_interfaces = |own: usize| {
            let found = steps.iter().position(|it| *it == (own, Step::Interfaces));
            found.expect("a crate that others depend on has interfaces")
        };
        let task = |&(own, step): &(usize, Step)| {
            let Unit { own, sources, .. } = &self.units[own];
            let used = own.dependencies.iter();
            let used = used.filter_map(|name| self.number_of.get(name.as_str()));
            // Others may wait for an interface, and nobody for the rest.
            let ahead = match step {
                Step::Interfaces => u64::MAX / 2,
                Step::Bodies | Step::TestList => 0,
            };
            Task {
                waits_for: used.map(|own| writes_interfaces(*own)).collect(),
                weight: ahead + sources.bytes,
            }
        };
        steps.iter().map(task).collect()
    }

    /// The command line of a step, without how many threads it may have.
    fn words(&self, step: Step, unit: &Unit) -> Vec<Word> {
        let own = unit.own;
        let name = &own.name;
        let text = |word: &str| Word::Text(word.to_string());
        let output = |end: &str| Word::Write(PathBuf::from(format!("{name}.{end}")));
        let mut words = vec![
            text("--library-crates"),
            Word::Text(STANDARD_LIBRARY.join(",")),
        ];
        words.extend([text("--crate-name"), text(name), text("--output")]);
        match step {
            // The compiler refuses any other extension for the second file.
            Step::Interfaces => {
                words.extend([output("rti"), text("--codegen-output"), output("rtc")])
            }
            Step::Bodies => {
                words.push(output("bodies"));
                // What calls the tests borrows nothing that has to be fast.
                if matches!(unit.purpose, Purpose::Part | Purpose::Tested) {
                    words.extend([text("--references-output"), output("references")]);
                }
            }
            Step::TestList => words.push(output("tests")),
        }
        words.extend(
            crate_options(own, self.front_end.target)
                .into_iter()
                .map(Word::Text),
        );
        match (unit.purpose, self.front_end.crates.last()) {
            (Purpose::Tested, _) => words.push(text("--tests")),
            (Purpose::WithIo, Some(tested)) => {
                let interface = &self.interfaces_of(&tested.name).interface;
                words.extend([text("--if-io-tests"), Word::Read(interface.clone())]);
            }
            _ => {}
        }
        for used in &own.dependencies {
            let Interfaces { interface, layouts } = self.interfaces_of(used);
            words.extend([text("--interface"), Word::Read(interface.clone())]);
            words.extend([text("--codegen-interface"), Word::Read(layouts.clone())]);
        }
        words.push(text(&own.root));
        words
    }

    /// The hash of all that decides what a step writes.
    fn key(&self, step: Step, words: &[Word], sources: &Sources) -> String {
        let word = |word: &Word| match word {
            Word::Text(text) => Value::Text(text.clone()),
            Word::Read(file) => Value::List(vec![Value::Text(file.hash.clone())]),
            Word::Write(_) => Value::Null,
        };
        let compiler = &self.front_end.toolchain.compiler.hash;
        let first = [KEY_FORMAT, step.name(), compiler, &sources.hash];
        let first = first.map(|text| Value::Text(text.to_string()));
        let all = first.into_iter().chain(words.iter().map(word)).collect();
        sha256::hex(Value::List(all).to_string().as_bytes())
    }

    /// Takes the outputs of a step from the store, or runs it and stores them.
    fn find_or_run(&self, step: Step, unit: &Unit, threads: usize) -> Result<Vec<Hashed>, Problem> {
        let FrontEnd { run, toolchain, .. } = *self.front_end;
        let Unit { own, sources, .. } = unit;
        let failed = |error| cannot("use", run.store(), error);
        let folder = run.make_folder("crates").map_err(failed)?;
        let words = self.words(step, unit);
        let output = |word: &Word| match word {
            Word::Write(name) => Some(folder.join(name)),
            _ => None,
        };
        let paths: Vec<PathBuf> = words.iter().filter_map(output).collect();
        let files: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let key = self.key(step, &words, sources);
        let hashed = |hashes: Vec<String>| {
            let files = paths.iter().cloned().zip(hashes);
            files.map(|(path, hash)| Hashed { path, hash }).collect()
        };
        if let Some(hashes) = run.find(step.kind(), &key, &files).map_err(failed)? {
            return Ok(hashed(hashes));
        }

        self.run.fetch_add(1, Ordering::Relaxed);
        let output = self.start(step, &words, unit.folder, threads, &folder)?;
        if !sources.are_current() {
            return Err(Problem::Outdated);
        }
        if !toolchain.is_current() {
            return Err("the toolchain changed while it was used. Run this again"
                .to_string()
                .into());
        }
        let said = said(&output);
        if !output.status.success() {
            return Err(Problem::Refused(refusal(&own.name, &said, &output)));
        }
        if said.is_empty() {
            return Ok(hashed(run.put(step.kind(), &key, &files).map_err(failed)?));
        }
        // If the outputs were stored, nobody would see again what the compiler said about them.
        eprint!("{said}");
        let hashes: Result<Vec<String>, _> = files.iter().map(|file| hash(file)).collect();
        Ok(hashed(hashes.map_err(failed)?))
    }

    /// Runs a step, with nothing of the user's environment, in the folder that the sources are in. Its outputs go to the other one.
    fn start(
        &self,
        step: Step,
        words: &[Word],
        sources: &Path,
        threads: usize,
        folder: &Path,
    ) -> Result<Output, String> {
        let compiler = &self.front_end.toolchain.compiler.path;
        let mut command = Command::new(compiler);
        command.env_clear().current_dir(sources).arg(step.name());
        command.arg("--threads").arg(threads.to_string());
        for word in words {
            match word {
                Word::Text(text) => command.arg(text),
                Word::Read(file) => command.arg(&file.path),
                Word::Write(name) => command.arg(folder.join(name)),
            };
        }
        process::output(&mut command).map_err(|error| cannot("start", compiler, error))
    }
}

/// The options that say how a crate is compiled. Each step that reads its sources needs the same.
pub fn crate_options(own: &Crate, target: Target) -> Vec<String> {
    let name = &own.name;
    let mut words = vec!["--cfg-target".to_string(), target.cfg_name().to_string()];
    let mut add = |option: &str, value: String| words.extend([option.to_string(), value]);
    add("--edition", format!("{name}/{}", own.edition));
    for feature in &own.features {
        add("--feature", format!("{name}/{feature}"));
    }
    for (variable, value) in &own.env {
        add("--env", format!("{name}/{variable}={value}"));
    }
    if !own.debug_assertions {
        add("--no-debug-assertions", name.clone());
    }
    words
}

impl Step {
    /// The compiler's name for it.
    fn name(self) -> &'static str {
        match self {
            Step::Interfaces => "interface",
            Step::Bodies => "bodies",
            Step::TestList => "test-list",
        }
    }

    fn kind(self) -> Kind {
        match self {
            Step::Interfaces => Kind::Interfaces,
            Step::Bodies => Kind::Bodies,
            Step::TestList => Kind::Tests,
        }
    }
}

/// All that a program wrote.
pub fn said(output: &Output) -> String {
    [&output.stdout, &output.stderr]
        .map(|text| String::from_utf8_lossy(text))
        .concat()
}

/// What to tell when the compiler has not ended well.
pub fn refusal(name: &str, said: &str, output: &Output) -> Report {
    // It ends with 1 once it has said what is wrong.
    if output.status.code() == Some(1) && !said.trim().is_empty() {
        return Report::read(name, said);
    }
    let problem = format!(
        "the compiler itself failed on this crate ({}). {said}",
        output.status
    );
    Report::plain(Some(name), problem.trim_end().to_string())
}
