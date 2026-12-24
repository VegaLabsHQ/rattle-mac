//! Runs the tests of a crate, each in a process of its own, and tells which have failed.
//!
//! What counts as a failure is what the official `bazel/run_tests.sh` says. A program that calls tests (`bazel/harness`) gets the id
//! of one, and ends with [`PASSED`] once that has returned.

use crate::files::cannot;
use crate::process;
use crate::schedule::{Task, run_tasks};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::num::NonZeroUsize;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How a program that calls tests ends after one has returned. It isn't 0, so that a test that ends the process itself doesn't pass.
const PASSED: u8 = 50;
const RETURNED_AN_ERROR: u8 = 51;
const NO_SUCH_TEST: u8 = 52;

/// A shell gives this and the number of the signal for a program that one has ended.
const OF_SIGNALS: u8 = 128;
/// The runtime ends a panic with SIGILL.
const PANICKED: u8 = OF_SIGNALS + 4;
/// It ends with SIGTRAP what runs out of stack or memory.
const RAN_OUT_OF_ROOM: u8 = OF_SIGNALS + 5;
/// Nobody can catch SIGKILL.
const KILLED: u8 = OF_SIGNALS + 9;

/// What each program that calls tests has in it, for when [`Runner`] starts it.
pub const PROCESS: [(&str, &str); 1] = [("test.c", include_str!("../parts/test.c"))];

/// Tells that file about the test.
const VARIABLE: &str = "VRC_TEST";

/// Starts a program that macOS ends once it takes more memory than it may.
const LIMITER: &str = "/usr/sbin/taskpolicy";

const KILL_CHILDREN: &str = "/usr/bin/pkill";

/// More bytes than any test writes on purpose. One that never stops would fill the disk.
pub const MOST_WRITTEN: u64 = 256 << 20;

/// How much is kept of what a test that failed has written, of the end of each of its two outputs.
const MOST_SHOWN: u64 = 64 << 10;

/// How long it can take until macOS has checked a new program, which it does before it first runs. That was up to 70 seconds.
const FIRST_START: Duration = Duration::from_secs(600);

/// The longest time between two looks at a test that runs.
const LONGEST_PAUSE: Duration = Duration::from_millis(10);

/// A test, as the compiler lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Test {
    /// What a program calls it by
    pub id: String,
    /// Its path, which starts with the crate
    pub name: String,
    /// How it has to end
    pub expected: Expected,
}

/// How a test has to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    /// It returns, and what it returns is no error.
    Return,
    /// It panics, and the message has these bytes in it.
    Panic(Vec<u8>),
    /// It isn't run.
    Ignored,
}

/// How a process has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// By itself, or by a signal, with what a shell gives for that
    Status(u8),
    /// It took longer than it may.
    OverTime,
    /// It wrote more than it may to its outputs.
    OverSize,
}

/// How a test went.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// Why it has failed, if it has
    pub problem: Option<String>,
    /// How long it took
    pub time: Duration,
    /// What it wrote, if it has failed
    pub output: String,
}

/// What runs the tests of a crate.
pub struct Runner<'a> {
    /// The programs that call them. A test is in one of these.
    pub programs: &'a [PathBuf],
    /// How long a test may take
    pub seconds: u32,
    /// How much memory it may take, in MiB
    pub most_memory: u32,
    /// How many bytes it may write to its standard output and its standard error
    pub most_written: u64,
    /// Whether a panic ends the process by its signal, of which macOS writes a crash report
    pub has_signals: bool,
    /// A folder for what the tests write
    pub folder: &'a Path,
}

/// Reads the compiler's list. A line is `ID NAME`, and `ignored` or `panics TEXT` may follow, with the text in hexadecimal.
///
/// # Errors
///
/// If a line is something else.
pub fn read_list(list: &str) -> Result<Vec<Test>, String> {
    let read = |line: &str| {
        let words: Vec<&str> = line.split(' ').collect();
        let (id, name, expected) = match words[..] {
            [id, name] => (id, name, Expected::Return),
            [id, name, "ignored"] => (id, name, Expected::Ignored),
            [id, name, "panics", text] => (id, name, Expected::Panic(bytes_of(text)?)),
            _ => return None,
        };
        Some(Test {
            id: id.to_string(),
            name: name.to_string(),
            expected,
        })
    };
    let read =
        |line: &str| read(line).ok_or_else(|| format!("`{line}` is no line of a list of tests"));
    list.lines().map(read).collect()
}

/// The bytes that a text in hexadecimal stands for.
fn bytes_of(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes().chunks(2);
    let byte = |pair: &[u8]| match pair {
        [_, _] => u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok(),
        _ => None,
    };
    digits.map(byte).collect()
}

/// How a program has ended, in the one number that a shell gives for it.
pub fn shell_status(status: ExitStatus) -> u8 {
    let small = |number: i32| {
        u8::try_from(number).expect("macOS has 8 bits for an exit code, and 31 signals")
    };
    match (status.code(), status.signal()) {
        (Some(code), _) => small(code),
        (None, Some(signal)) => OF_SIGNALS + small(signal),
        (None, None) => unreachable!("a program ends in one of these two ways"),
    }
}

/// Why a test has failed that has ended like this, after it wrote this to its standard error. Nothing if it has passed.
pub fn problem_of(expected: &Expected, ending: Ending, errors: &[u8]) -> Option<String> {
    let why = match (expected, ending) {
        (Expected::Return, Ending::Status(PASSED)) => return None,
        (Expected::Panic(text), Ending::Status(PANICKED)) => {
            if has_message(errors, text) {
                return None;
            }
            "panicked without the expected message"
        }
        (_, Ending::Status(PASSED)) => "didn't panic",
        (_, Ending::Status(RETURNED_AN_ERROR)) => "returned an error",
        (_, Ending::Status(PANICKED)) => "panicked",
        (_, Ending::Status(RAN_OUT_OF_ROOM)) => "ran out of room",
        (_, Ending::Status(status)) => return Some(format!("status {status}")),
        (_, Ending::OverTime) => "timed out",
        (_, Ending::OverSize) => "wrote more than it may",
    };
    Some(why.to_string())
}

/// Whether the message of a panic has this text. The message follows the last `panicked: ` or `panicked at LOCATION:` that starts a
/// line, or else the first one, and has no line end after it.
fn has_message(errors: &[u8], text: &[u8]) -> bool {
    const WORD: &[u8] = b"panicked";
    let errors = errors.strip_suffix(b"\n").unwrap_or(errors);
    let message_after = |at: usize| {
        let rest = &errors[at + WORD.len()..];
        if let Some(message) = rest.strip_prefix(b": ") {
            return Some(message);
        }
        let location = rest.strip_prefix(b" at ")?;
        let end = location.iter().position(|byte| *byte == b'\n')?;
        location[..end]
            .ends_with(b":")
            .then(|| &location[end + 1..])
    };
    let is_word = |at: &usize| errors[*at..].starts_with(WORD);
    let places: Vec<usize> = (0..errors.len()).filter(is_word).collect();
    let starts_line = |at: &&usize| **at == 0 || errors[**at - 1] == b'\n';
    let after = |at: &usize| message_after(*at);
    let last = places.iter().rev().filter(starts_line).find_map(after);
    let message = last.or_else(|| places.iter().find_map(after));
    let has_text =
        |message: &[u8]| text.is_empty() || message.windows(text.len()).any(|it| it == text);
    // A panic with no message at all still is one.
    message.map_or(text.is_empty(), has_text)
}

impl Runner<'_> {
    /// Starts each program once with no test to call, so that no test has to wait until macOS has checked it.
    ///
    /// # Errors
    ///
    /// If a program can't be started or doesn't say that it has no such test.
    pub fn prepare(&self) -> Result<(), String> {
        for program in self.programs {
            let (ending, _, [output, errors]) = self.start(program, "none", FIRST_START)?;
            if ending != Ending::Status(NO_SUCH_TEST) {
                let said = [output, errors].map(|file| end_of(&file).unwrap_or_default());
                let program = program.display();
                return Err(format!(
                    "{program} doesn't run ({ending:?}):\n{}",
                    said.concat()
                ));
            }
        }
        Ok(())
    }

    /// Runs all tests but the ignored ones, this many at a time. Gives each with its outcome, in their order, as soon as those before it
    /// have ended.
    ///
    /// # Errors
    ///
    /// If something can't be started, read or written.
    pub fn run(
        &self,
        tests: &[Test],
        jobs: NonZeroUsize,
        give: impl FnMut(&Test, Option<&Outcome>) + Send,
    ) -> Result<(), String> {
        let any = |_: &Test| Task {
            waits_for: Vec::new(),
            weight: 0,
        };
        let tasks: Vec<Task> = tests.iter().map(any).collect();
        // The number of the next test to give, and what has ended before it was its turn.
        let ended = Mutex::new((0, BTreeMap::new(), give));
        let results = run_tasks(&tasks, jobs, |number, _| {
            let test = &tests[number];
            let outcome = match test.expected {
                Expected::Ignored => None,
                _ => Some(self.run_one(test)?),
            };
            let mut ended = ended.lock().unwrap_or_else(PoisonError::into_inner);
            let (next, waiting, give) = &mut *ended;
            waiting.insert(number, outcome);
            while let Some(outcome) = waiting.remove(next) {
                give(&tests[*next], outcome.as_ref());
                *next += 1;
            }
            Ok(())
        });
        results.into_iter().flatten().collect()
    }

    fn run_one(&self, test: &Test) -> Result<Outcome, String> {
        let limit = Duration::from_secs(self.seconds.into());
        let mut programs = self.programs.iter();
        let mut program = programs.next().expect("there is a program for the tests");
        loop {
            let (ending, time, [output, errors]) = self.start(program, &test.id, limit)?;
            if ending == Ending::Status(NO_SUCH_TEST)
                && let Some(other) = programs.next()
            {
                program = other;
                continue;
            }
            let failed = |error| cannot("read", self.folder, error);
            let said = read_all(&errors).map_err(failed)?;
            let mut problem = problem_of(&test.expected, ending, &said);
            if ending == Ending::Status(KILLED) {
                let most = self.most_memory;
                problem = Some(format!(
                    "was killed, as macOS does if a test takes more than {most} MiB"
                ));
            }
            let written = match problem {
                Some(_) => [end_of(&output), end_of(&errors)],
                None => [Ok(String::new()), Ok(String::new())],
            };
            let [output, errors] = written.map(|it| it.map_err(failed));
            return Ok(Outcome {
                problem,
                time,
                output: output? + &errors?,
            });
        }
    }

    /// Runs a program for a test. Gives how it ended, how long it took, and what it wrote to its two outputs.
    fn start(
        &self,
        program: &Path,
        id: &str,
        limit: Duration,
    ) -> Result<(Ending, Duration, [File; 2]), String> {
        let run = || {
            let files = [scratch_file(self.folder)?, scratch_file(self.folder)?];
            let mut command = Command::new(LIMITER);
            command.arg("-m").arg(self.most_memory.to_string());
            command.arg(program).arg(id).stdin(Stdio::null());
            command
                .stdout(files[0].try_clone()?)
                .stderr(files[1].try_clone()?);
            let signals = if self.has_signals { " signals" } else { "" };
            command.env(VARIABLE, format!("{}{signals}", limit.as_secs()));
            let start = Instant::now();
            let mut child = process::start(&mut command)?;
            let ending = self.wait(&mut child, start, limit, &files)?;
            Ok((ending, start.elapsed(), files))
        };
        run().map_err(|error: io::Error| cannot("run", program, error))
    }

    /// Waits until a process ends, or ends it once it takes too long or writes too much.
    fn wait(
        &self,
        child: &mut Child,
        start: Instant,
        limit: Duration,
        files: &[File; 2],
    ) -> io::Result<Ending> {
        let mut pause = Duration::from_micros(500);
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Ending::Status(shell_status(status)));
            }
            let mut written = 0;
            for file in files {
                written += file.metadata()?.len();
            }
            let is_late = start.elapsed() >= limit;
            if is_late || written > self.most_written {
                // It may wait for a program that it has started, which would then never end.
                let id = child.id().to_string();
                process::start(Command::new(KILL_CHILDREN).args(["-KILL", "-P", &id]))?.wait()?;
                child.kill()?;
                child.wait()?;
                return Ok(if is_late {
                    Ending::OverTime
                } else {
                    Ending::OverSize
                });
            }
            sleep(pause);
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }
}

/// A new file that is gone once nobody has it open. A test may leave a process that still writes to its own.
fn scratch_file(folder: &Path) -> io::Result<File> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = folder.join(COUNT.fetch_add(1, Ordering::Relaxed).to_string());
    let file = File::options()
        .read(true)
        .append(true)
        .create_new(true)
        .open(&path)?;
    fs::remove_file(path)?;
    Ok(file)
}

fn read_all(mut file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The end of what a file has, or all of it if that isn't much.
fn end_of(mut file: &File) -> io::Result<String> {
    let left_out = file.metadata()?.len().saturating_sub(MOST_SHOWN);
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(left_out))?;
    file.take(MOST_SHOWN).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(if left_out == 0 {
        text.into_owned()
    } else {
        format!("(without the first {left_out} bytes)\n{text}")
    })
}
