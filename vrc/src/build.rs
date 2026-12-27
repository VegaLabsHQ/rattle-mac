//! `vrc build`: builds a program to an executable, or a library to an archive, with no proofs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use translate::Sanitizer;
use vrc::bundle::App;
use vrc::compile::Failure;
use vrc::files::cannot;
use vrc::json::Value;
use vrc::link::{debug_info_for, install_folder};
use vrc::lock::{OutputLock, hidden_beside};
use vrc::manifest::{Crate, Manifest};
use vrc::modules::Clang;
use vrc::options::{Common, Words};
use vrc::pins::{AppleTools, tools_for};
use vrc::profile::{Level, Profile};
use vrc::program::Maker;
use vrc::sanitize;
use vrc::toolchain::Toolchain;

pub(crate) const RELEASE: &str = "--release";
const DSYM: &str = "--dsym";
const OUT: &str = "--out";
const TIMINGS: &str = "--timings";

/// What a command line asks to build.
pub(crate) struct Request {
    pub(crate) common: Common,
    level: Level,
    /// Whether to write the debug information too
    has_dsym: bool,
    pub(crate) sanitizer: Option<Sanitizer>,
    /// Where the program goes, unless that is the usual place
    out: Option<PathBuf>,
    /// Where to write how long each part took
    timings: Option<PathBuf>,
}

/// What a build took, by its parts.
struct Timings {
    /// To read the manifest, the toolchain and the pins, and to wait for another build
    start: Duration,
    /// To compile the crates to MIR
    front_end: Duration,
    /// How many of its steps weren't in the store, and how many there are
    steps: (usize, usize),
    /// To make modules of all MIR
    translation: Duration,
    /// To compile those that weren't in the store, and what the program has besides them
    modules: Duration,
    /// How many of them weren't, and how many there are
    objects: (usize, usize),
    linking: Duration,
}

/// What the command says about itself.
pub const USAGE: &str = "\
build   build a program, with no proofs. One whose crate is a `library` in the manifest gives an archive for C programs
  --release        optimize it for a release (default: for whoever waits for the build)
  --dsym           also write NAME.dSYM beside the program, by which crash reports have lines of the source
  --sanitize WHAT  have it check each access of memory while it runs: `address` finds those outside of what is
                   allocated, and `thread` those that race with another thread. This writes NAME.dSYM too
  --out FILE       where the program goes (default: build/dev/NAME or build/release/NAME beside the manifest, and
                   build/dev-WHAT/NAME or build/release-WHAT/NAME if it checks itself. The file of a library is libNAME.a)
  --timings FILE   where to write how long each part of the build took, as JSON";

/// Runs the command with the arguments after its name.
pub fn run(arguments: &[String]) -> ExitCode {
    match Request::read(arguments, false) {
        Ok((request, _)) => match request.build() {
            Ok(_) => ExitCode::SUCCESS,
            Err(failure) => crate::fail(&failure, request.common.is_json),
        },
        Err(problem) => crate::refuse(&format!("vrc build: {problem}")),
    }
}

impl Request {
    /// Reads a command line. Gives what follows `--` too, if there may be something.
    pub(crate) fn read(
        arguments: &[String],
        has_rest: bool,
    ) -> Result<(Self, Vec<String>), String> {
        let flags = [&Common::FLAGS[..], &[RELEASE, DSYM]].concat();
        let options = [&Common::OPTIONS[..], &[OUT, TIMINGS, sanitize::OPTION]].concat();
        let words = Words::read(arguments, &flags, &options, has_rest)?;
        let sanitizer = words.value(sanitize::OPTION).map(sanitize::named);
        let request = Request {
            common: Common::of(&words)?,
            level: level(&words),
            has_dsym: words.has(DSYM) || sanitizer.is_some(),
            sanitizer: sanitizer.transpose()?,
            out: words.value(OUT).map(PathBuf::from),
            timings: words.value(TIMINGS).map(PathBuf::from),
        };
        Ok((request, words.into_rest()))
    }

    /// Builds the program, and gives the path of the executable to start. That is the one in its app, if it has one. The path of a
    /// library is that of its archive.
    pub(crate) fn build(&self) -> Result<PathBuf, Failure> {
        let start = Instant::now();
        let common = &self.common;
        let output = self.output(&self.manifest()?)?;
        let _lock = take_lock(&output)?;
        // Someone may have changed it while this has waited.
        let manifest = self.manifest()?;
        let name = &manifest.program;
        if self.output(&manifest)? != output {
            return Err(Failure::Other(format!(
                "the program was renamed to `{name}` while this has waited. Run it again"
            )));
        }
        let bundle = manifest.link.bundle.as_ref();
        let app = bundle.map(|bundle| App::new(bundle, name, manifest.minimum_system));
        let app = app.transpose()?;
        let crates = manifest.needed_crates();
        let toolchain = Toolchain::own(common.jobs)?;
        let tools = tools_for(manifest.target, &common.home)?;
        let run = crate::check::start(&common.store)?;
        let debug_info = debug_info_for(&output);
        let app_folder = app.as_ref().map(|app| app.beside(&output));
        let written = [Some(output.clone()), Some(debug_info.clone()), app_folder];
        let outputs: Vec<PathBuf> = written.into_iter().flatten().flat_map(outputs_of).collect();
        let started = Instant::now();
        let compiled =
            crate::check::compile(common, manifest.target, &crates, &toolchain, &run, &outputs)?;
        let checked = Instant::now();

        let clang = clang(&tools, self.level, self.sanitizer, &manifest);
        let folder = crate::check::folder_of(&common.manifest);
        let maker = Maker::new(clang, &toolchain, &[], &manifest, folder, &run, common.jobs)?;
        let prepared = checked.elapsed();
        let made = if is_library(&manifest) {
            maker.make_library(name, &compiled.files(), &output)?
        } else {
            maker.make(name, &compiled.files(), &output)?
        };
        let installing = Instant::now();
        if self.has_dsym {
            install_folder(&debug_info, |folder| maker.write_debug_info(&made, folder))?;
        }
        let app = app.map(|app| app.install(&made.program, &output));
        let app = app.transpose()?;

        let objects = &made.objects;
        let timings = Timings {
            start: started - start,
            front_end: checked - started,
            steps: (compiled.run, compiled.steps),
            translation: objects.translating,
            modules: prepared + objects.compiling,
            objects: (objects.compiled, objects.files.len()),
            linking: made.linking + installing.elapsed(),
        };
        if let Some(path) = &self.timings {
            let written = fs::write(path, format!("{}\n", timings.value()));
            written.map_err(|error| cannot("write", path, error))?;
        }
        let program = app.unwrap_or(output);
        eprintln!(
            "vrc: built {} in {:.2} s ({timings})",
            program.display(),
            start.elapsed().as_secs_f64()
        );
        Ok(program)
    }

    /// Reads the manifest, and refuses to do for a library what only a whole program can have.
    pub(crate) fn manifest(&self) -> Result<Manifest, String> {
        let manifest = Manifest::read(&self.common.manifest).map_err(|error| error.to_string())?;
        let name = &manifest.program;
        if is_library(&manifest) {
            let what = if self.sanitizer.is_some() {
                "checked while it runs"
            } else if self.has_dsym {
                "given debug information of its own"
            } else if manifest.link.bundle.is_some() {
                "put in an app"
            } else {
                return Ok(manifest);
            };
            return Err(format!(
                "`{name}` is a library, and only a program with a main can be {what}"
            ));
        }
        if manifest.check_runs_here().is_err() {
            let target = manifest.target.name();
            return Err(format!(
                "`{name}` has a main, and only a library can be built for `{target}`, where the main is that of an app"
            ));
        }
        Ok(manifest)
    }

    /// Where the executable or the archive goes.
    fn output(&self, manifest: &Manifest) -> Result<PathBuf, String> {
        let name = &manifest.program;
        let name = if is_library(manifest) {
            format!("lib{name}.a")
        } else {
            name.clone()
        };
        let usual = || usual_output(&self.common, self.level, self.sanitizer, &name);
        place(&self.out.clone().unwrap_or_else(usual))
    }
}

/// Whether the program of a manifest has no `main`, which is C's then.
pub(crate) fn is_library(manifest: &Manifest) -> bool {
    let is_own = |own: &Crate| own.name == manifest.program && own.library;
    manifest.crates.iter().any(is_own)
}

/// What a command line asks to build a program for.
pub(crate) fn level(words: &Words) -> Level {
    if words.has(RELEASE) {
        Level::Release
    } else {
        Level::Dev
    }
}

/// Where a program goes if no command line says it.
pub(crate) fn usual_output(
    common: &Common,
    level: Level,
    sanitizer: Option<Sanitizer>,
    name: &str,
) -> PathBuf {
    let folder = match sanitizer {
        None => level.name().to_string(),
        Some(sanitizer) => format!("{}-{}", level.name(), sanitizer.name()),
    };
    let programs = common.manifest.with_file_name("build");
    programs.join(folder).join(name)
}

/// The path that the system has for an output. Makes the folder that it is in if there is none.
pub(crate) fn place(output: &Path) -> Result<PathBuf, String> {
    let file = output
        .file_name()
        .ok_or_else(|| cannot("write", output, "it names no file"))?;
    let folder = match output.parent() {
        Some(folder) if folder != Path::new("") => folder,
        _ => Path::new("."),
    };
    let made = fs::create_dir_all(folder).and_then(|()| folder.canonicalize());
    Ok(made
        .map_err(|error| cannot("make", folder, error))?
        .join(file))
}

/// Waits until no other build writes this output, and lets none do so as long as the lock is there.
pub(crate) fn take_lock(output: &Path) -> Result<OutputLock, String> {
    OutputLock::take(output, |owner| {
        let output = output.display();
        eprintln!("vrc: waiting for another build of {output}: {owner}");
    })
}

/// All that a build writes for one output.
pub(crate) fn outputs_of(output: PathBuf) -> [PathBuf; 3] {
    let (lock, partial) = (
        OutputLock::file_for(&output),
        hidden_beside(&output, "partial"),
    );
    [output, lock, partial]
}

/// Apple's tools, as a program of this manifest uses them.
pub(crate) fn clang<'a>(
    tools: &'a AppleTools,
    level: Level,
    sanitizer: Option<Sanitizer>,
    manifest: &Manifest,
) -> Clang<'a> {
    Clang {
        tools,
        profile: Profile::of(level, sanitizer),
        target: manifest.target,
        minimum_system: manifest.minimum_system,
        sanitizer,
        // Whoever looks for a mistake needs all callers, and an endless recursion has to end.
        keeps_frames: level == Level::Dev || sanitizer.is_some(),
    }
}

impl Timings {
    fn value(&self) -> Value {
        let seconds = |time: Duration| Value::Number(time.as_secs_f64());
        let count = |count: usize| Value::Number(count as f64);
        let fields = [
            ("start", seconds(self.start)),
            ("frontEnd", seconds(self.front_end)),
            ("translation", seconds(self.translation)),
            ("modules", seconds(self.modules)),
            ("linking", seconds(self.linking)),
            ("stepsRun", count(self.steps.0)),
            ("steps", count(self.steps.1)),
            ("modulesCompiled", count(self.objects.0)),
            ("modulesInAll", count(self.objects.1)),
        ];
        Value::Object(fields.map(|(name, value)| (name.to_string(), value)).into())
    }
}

impl std::fmt::Display for Timings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [front_end, translation, modules, linking] =
            [self.front_end, self.translation, self.modules, self.linking]
                .map(|it| it.as_secs_f64());
        let ((run, steps), (compiled, objects)) = (self.steps, self.objects);
        write!(
            f,
            "{run} of {steps} steps of the front end {front_end:.2} s, translation {translation:.2} s, \
             {compiled} of {objects} modules {modules:.2} s, linking {linking:.2} s"
        )
    }
}
