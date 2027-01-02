//! `vrc test`: builds the tests of a crate, and runs each in a process of its own.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::slice;
use std::time::Instant;
use vrc::compile::{Failure, FrontEnd, Harness, Tests};
use vrc::files::cannot;
use vrc::json::Value;
use vrc::manifest::{Crate, Manifest};
use vrc::options::{Common, Words};
use vrc::pins::apple_tools;
use vrc::profile::Level;
use vrc::program::Maker;
use vrc::testing::{MOST_WRITTEN, Outcome, PROCESS, Runner, Test, read_list};
use vrc::toolchain::Toolchain;

const FILTER: &str = "--filter";
const SECONDS: &str = "--seconds";
const MOST_MEMORY: &str = "--max-mib";
const SIGNALS: &str = "--signals";

const USUAL_SECONDS: u32 = 60;

/// As many tests as there are cores can run at once, and few need a tenth of this.
const USUAL_MOST_MEMORY: u32 = 2048;

/// What the command says about itself.
pub const USAGE: &str = "\
test    build the tests of a crate, and run each in a process of its own
  CRATE            the crate, which comes first. It is one of the manifest's, and need not be the program
  --release        test the code of a release (default: that of `build`)
  --filter TEXT    run only the tests that have this in their names
  --seconds COUNT  how long a test may take (default: 60)
  --max-mib COUNT  how much memory a test may take (default: 2048)
  --signals        let a panic end a test with its signal, of which macOS writes a crash report";

/// What a command line asks for.
struct Request {
    common: Common,
    level: Level,
    /// The name of the crate
    tested: String,
    /// What the names of the tests to run have in them
    filter: Option<String>,
    seconds: u32,
    most_memory: u32,
    has_signals: bool,
}

/// How many tests ended in which way.
#[derive(Default)]
struct Counts {
    passed: usize,
    failed: usize,
    ignored: usize,
}

/// Runs the command with the arguments after its name.
pub fn run(arguments: &[String]) -> ExitCode {
    let request = match Request::read(arguments) {
        Ok(request) => request,
        Err(problem) => return crate::refuse(&format!("vrc test: {problem}")),
    };
    match request.test() {
        Ok(Counts { failed: 0, .. }) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(crate::FAILED),
        Err(failure) => crate::fail(&failure, request.common.is_json),
    }
}

impl Request {
    fn read(arguments: &[String]) -> Result<Self, String> {
        let is_name = |(first, _): &(&String, &[String])| !first.starts_with('-');
        let (tested, rest) = arguments
            .split_first()
            .filter(is_name)
            .ok_or("the name of a crate has to come first")?;
        let flags = [&Common::FLAGS[..], &[crate::build::RELEASE, SIGNALS]].concat();
        let options = [&Common::OPTIONS[..], &[FILTER, SECONDS, MOST_MEMORY]].concat();
        let words = Words::read(rest, &flags, &options, false)?;
        Ok(Request {
            common: Common::of(&words)?,
            level: crate::build::level(&words),
            tested: tested.clone(),
            filter: words.value(FILTER).map(str::to_string),
            seconds: number(&words, SECONDS, USUAL_SECONDS)?,
            most_memory: number(&words, MOST_MEMORY, USUAL_MOST_MEMORY)?,
            has_signals: words.has(SIGNALS),
        })
    }

    /// Builds the programs that call the tests, and runs those.
    fn test(&self) -> Result<Counts, Failure> {
        let start = Instant::now();
        let common = &self.common;
        let mut toolchain = crate::toolchain(common)?;
        let (output, with_io) = (self.output("tests")?, self.output("io-tests")?);
        // Nobody else may write the programs until the last test has ended.
        let _lock = crate::take_lock(common, &mut toolchain, &output, crate::build::BUILD_OF)?;
        let manifest = Manifest::read(&common.manifest).map_err(|error| error.to_string())?;
        manifest.check_runs_here()?;
        let crates = manifest.crates_for(&self.tested);
        if crates.is_empty() {
            let name = &self.tested;
            return Err(Failure::Other(format!(
                "the manifest has no crate `{name}`"
            )));
        }
        let tools = apple_tools(&common.home)?;
        let run = crate::check::start(&common.store)?;
        let folder = crate::check::folder_of(&common.manifest);
        let harness = harness(&toolchain, &crates);
        let written = [output.clone(), with_io.clone()];
        let front_end = FrontEnd {
            toolchain: &toolchain,
            run: &run,
            folder,
            target: manifest.target,
            crates: &crates,
            harness: Some(&harness),
            outputs: &written.map(crate::build::outputs_of).concat(),
            jobs: common.jobs,
        };
        let compiled = front_end.compile()?;
        let files = compiled.files();
        let tests = compiled.tests.expect("the front end was given a harness");
        let wanted = self.wanted(&tests)?;

        let clang = crate::build::clang(&tools, self.level, None, &manifest);
        let maker = Maker::new(
            clang,
            &toolchain,
            &PROCESS,
            &manifest,
            folder,
            &run,
            common.jobs,
        )?;
        let mut programs = Vec::new();
        let plain = (&harness.plain, Some(&tests.plain), output);
        for (own, bodies, output) in [plain, (&harness.with_io, tests.with_io.as_ref(), with_io)] {
            if let Some(bodies) = bodies {
                let own_bodies = slice::from_ref(bodies);
                let bodies = [files.as_slice(), own_bodies].concat();
                maker.make(&own.name, &bodies, &output)?;
                programs.push(output);
            }
        }
        eprintln!(
            "vrc: built the tests of {} in {:.2} s",
            self.tested,
            start.elapsed().as_secs_f64()
        );
        let scratch = run.make_folder("tests");
        let runner = Runner {
            programs: &programs,
            seconds: self.seconds,
            most_memory: self.most_memory,
            most_written: MOST_WRITTEN,
            has_signals: self.has_signals,
            folder: &scratch.map_err(|error| cannot("use", run.store(), error))?,
        };
        self.run_tests(&runner, &wanted)
    }

    /// Where a program goes that calls tests. No crate has a name like these, so no other program goes there.
    fn output(&self, end: &str) -> Result<PathBuf, String> {
        let name = format!("{}-{end}", self.tested);
        let output = crate::build::usual_output(&self.common, self.level, None, &name);
        crate::build::place(&output)
    }

    /// Reads which tests there are, and leaves out those that nobody has asked for.
    fn wanted(&self, tests: &Tests) -> Result<Vec<Test>, String> {
        let list = &tests.list;
        let text = fs::read_to_string(list).map_err(|error| cannot("read", list, error))?;
        let mut wanted = read_list(&text)?;
        if let Some(filter) = &self.filter {
            wanted.retain(|test| test.name.contains(filter));
            // Otherwise nobody would see that a test has another name now.
            if wanted.is_empty() {
                let name = &self.tested;
                return Err(format!("no test of `{name}` has `{filter}` in its name"));
            }
        }
        Ok(wanted)
    }

    fn run_tests(&self, runner: &Runner, tests: &[Test]) -> Result<Counts, Failure> {
        runner.prepare()?;
        let start = Instant::now();
        let mut counts = Counts::default();
        let is_json = self.common.is_json;
        runner.run(tests, self.common.jobs, |test, outcome| {
            match outcome {
                None => counts.ignored += 1,
                Some(Outcome { problem: None, .. }) => counts.passed += 1,
                Some(_) => counts.failed += 1,
            }
            println!(
                "{}",
                if is_json {
                    json(test, outcome)
                } else {
                    line(test, outcome)
                }
            );
        })?;
        let Counts {
            passed,
            failed,
            ignored,
        } = counts;
        let seconds = start.elapsed().as_secs_f64();
        eprintln!("vrc: {passed} passed, {failed} failed, {ignored} ignored in {seconds:.2} s");
        Ok(counts)
    }
}

/// The official programs that call the tests of the last of these crates.
fn harness(toolchain: &Toolchain, crates: &[Crate]) -> Harness {
    let tested = &crates.last().expect("the tested crate is one of them").name;
    let program = |root: &str, end: &str| {
        let mut name = format!("{tested}_{end}");
        while crates.iter().any(|own| own.name == name) {
            name.push('_');
        }
        Crate {
            name,
            root: root.to_string(),
            dependencies: vec!["core".into(), tested.clone(), "std".into()],
            edition: 2024,
            features: Vec::new(),
            env: Default::default(),
            debug_assertions: true,
            library: false,
            sliced: false,
            unproved: Vec::new(),
        }
    };
    Harness {
        folder: toolchain.harness.clone(),
        plain: program("plain.rt", "tests"),
        with_io: program("with_io.rt", "io_tests"),
    }
}

/// Reads an option that is a number larger than 0.
fn number(words: &Words, option: &str, usual: u32) -> Result<u32, String> {
    let Some(text) = words.value(option) else {
        return Ok(usual);
    };
    let number = text.parse().ok().filter(|number| *number > 0);
    number.ok_or_else(|| format!("`{option}` needs a number that isn't 0, not `{text}`"))
}

/// Tells a person how a test went.
fn line(test: &Test, outcome: Option<&Outcome>) -> String {
    let name = &test.name;
    match outcome {
        None => format!("ignored {name}"),
        Some(Outcome { problem: None, .. }) => format!("ok      {name}"),
        Some(Outcome {
            problem: Some(problem),
            output,
            ..
        }) => format!("FAILED  {name}: {problem}\n{output}"),
    }
}

/// Tells another program how a test went.
fn json(test: &Test, outcome: Option<&Outcome>) -> String {
    let text = |text: &str| Value::Text(text.to_string());
    let result = match outcome {
        None => "ignored",
        Some(Outcome { problem: None, .. }) => "pass",
        Some(_) => "fail",
    };
    let mut fields = vec![("test", text(&test.name)), ("result", text(result))];
    if let Some(Outcome {
        problem,
        time,
        output,
    }) = outcome
    {
        fields.push(("seconds", Value::Number(time.as_secs_f64())));
        if let Some(problem) = problem {
            fields.extend([("reason", text(problem)), ("output", text(output))]);
        }
    }
    let fields = fields.into_iter();
    Value::Object(
        fields
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    )
    .to_string()
}
