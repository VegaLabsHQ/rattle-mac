//! Runs a proving step of the official compiler, measures it, and keeps what it made.
//!
//! Beside each output is a record: the hash of all that the output was made from, and of the output itself. A step whose record is
//! still right isn't run again. The proof checker trusts what it finds in the folder `OUTPUT.cache`, so that folder is empty
//! before each step and gone after it.

use crate::prove::child;
use crate::prove::heavy::{Machine, wait_for_memory};
use crate::prove::inputs::{Inputs, ProofFile};
use std::fmt;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use translate::sha256;
use vrc::compile::{Failure, refusal, said};
use vrc::files::{cannot, hash, if_there};
use vrc::json::{Value, parse};
use vrc::process;
use vrc::report::Report;
use vrc::store::remove_tree;
use vrc::toolchain::Toolchain;

/// Changes when a record has to be made again and nothing else in it tells.
const RECORD_FORMAT: &str = "vrc proof 1";

/// The most memory that a step may take. macOS ends it at that. It is chosen for a computer with 24 GB that does other work too.
const MOST_BYTES: u64 = 14_000_000_000;

/// Work that takes more than this is heavy, and runs alone.
const HEAVY_BYTES: u64 = 5_000_000_000;

/// The step that is always heavy, since only one theorem at a time is proved on this computer.
pub const THEOREM: &str = "theorem";

/// What `time` writes when a signal has ended the program.
const ENDED: &str = "time: command terminated abnormally";

/// What a step took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub seconds: f64,
    /// The most memory at once: that which was resident, or that which macOS counts for the process, if that is more
    pub bytes: u64,
}

/// What a step made.
#[derive(Clone, Debug)]
pub struct Made {
    /// The output. Those that belong to it are beside it
    pub path: PathBuf,
    /// The hash of all of them
    pub hash: String,
    /// What it took when it was made, if that is known. A release doesn't say it
    pub cost: Option<Cost>,
    /// What the compiler said about it, such as the limits that a verdict is for
    notes: String,
}

/// A word of a command line. The record of a step has the hash of all of them.
pub enum Word {
    Text(String),
    /// A file that is read, after some text. Its path doesn't count, but its hash does.
    Read {
        start: String,
        path: PathBuf,
        hash: String,
    },
}

/// A step to run.
pub struct Step<'a> {
    /// The compiler's name for it
    pub name: &'static str,
    pub crate_name: &'a str,
    /// The folder that the compiler works in
    pub folder: &'a Path,
    pub output: PathBuf,
    /// The ends of the names of what it writes beside the output
    pub beside: &'static [&'static str],
    /// A folder that the output starts as a copy of
    pub copy_of: Option<&'a Path>,
    pub words: Vec<Word>,
    /// The files of the crate, if it reads them
    pub inputs: Option<&'a Inputs>,
    pub threads: usize,
    /// How much memory has to be there before it starts
    pub bytes: u64,
}

/// Runs steps on this computer.
pub struct Runner<'a> {
    /// Has the compiler, as it was when this program started
    pub toolchain: &'a Toolchain,
    pub machine: Machine,
}

impl Cost {
    /// What several steps take one after the other.
    pub fn sum(all: impl IntoIterator<Item = Cost>) -> Cost {
        all.into_iter().fold(Cost::default(), |sum, own| Cost {
            seconds: sum.seconds + own.seconds,
            bytes: sum.bytes.max(own.bytes),
        })
    }
}

impl fmt::Display for Cost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:.1} s, at most {:.1} GB",
            self.seconds,
            self.bytes as f64 / 1e9
        )
    }
}

/// Words that are only text.
pub fn texts<T: Into<String>>(words: impl IntoIterator<Item = T>) -> impl Iterator<Item = Word> {
    words.into_iter().map(|word| Word::Text(word.into()))
}

/// An option with a file.
pub fn option(name: &str, path: &Path, hash: &str) -> [Word; 2] {
    let file = Word::Read {
        start: String::new(),
        path: path.to_path_buf(),
        hash: hash.to_string(),
    };
    [Word::Text(name.to_string()), file]
}

/// The options that give the compiler these files of the proof checker.
pub fn proof_files<'a>(name: &'a str, files: &'a [ProofFile]) -> impl Iterator<Item = Word> + 'a {
    files.iter().flat_map(move |file| {
        let own = Word::Read {
            start: format!("{}=", file.name),
            path: PathBuf::from(&file.path),
            hash: file.hash.clone(),
        };
        [Word::Text(name.to_string()), own]
    })
}

impl Word {
    /// What the compiler is given.
    fn text(&self) -> String {
        match self {
            Word::Text(text) => text.clone(),
            Word::Read { start, path, .. } => format!("{start}{}", path.display()),
        }
    }

    fn key(&self) -> Value {
        match self {
            Word::Text(text) => Value::Text(text.clone()),
            Word::Read { start, hash, .. } => {
                Value::List([start, hash].map(|text| Value::Text(text.clone())).into())
            }
        }
    }
}

impl Step<'_> {
    /// The hash of all that decides the output.
    fn key(&self, compiler: &str) -> String {
        let sources = self.inputs.map_or("", |inputs| &inputs.sources.hash);
        let first = [RECORD_FORMAT, compiler, self.name, self.crate_name, sources];
        let first = first.map(|text| Value::Text(text.to_string()));
        let all = first.into_iter().chain(self.words.iter().map(Word::key));
        sha256::hex(Value::List(all.collect()).to_string().as_bytes())
    }

    /// The output and all that belongs to it.
    fn outputs(&self) -> Vec<PathBuf> {
        let beside = self.beside.iter().map(|end| beside(&self.output, end));
        [self.output.clone()].into_iter().chain(beside).collect()
    }

    /// The same as a hash.
    fn output_hash(&self) -> io::Result<String> {
        let hashes = self
            .outputs()
            .iter()
            .map(|path| tree_hash(path))
            .collect::<io::Result<Vec<_>>>()?;
        Ok(sha256::hex(hashes.join("\n").as_bytes()))
    }

    fn is_heavy(&self) -> bool {
        self.name == THEOREM || self.bytes > HEAVY_BYTES
    }
}

impl Runner<'_> {
    /// Gives what a step made before from the same inputs, or runs it.
    pub fn run(&self, step: &Step) -> Result<Made, Failure> {
        let failed = |error| cannot("use", &step.output, error);
        let key = step.key(&self.toolchain.compiler.hash);
        if let Some((_, made)) = read_record(&step.output)?.filter(|(own, _)| *own == key)
            && if_there(step.output_hash())
                .map_err(failed)?
                .is_some_and(|own| own == made.hash)
        {
            // Nobody should miss them only because this isn't the first run.
            eprint!("{}", made.notes);
            return Ok(made);
        }

        let [record, took, cache] = ["made", TOOK, "cache"].map(|end| beside(&step.output, end));
        let outputs = step.outputs();
        let clear = || {
            let mut all = outputs.iter().chain([&record, &took, &cache]);
            all.try_for_each(|path| remove(path)).map_err(failed)
        };
        clear()?;
        if let Some(folder) = step.copy_of {
            copy_tree(folder, &step.output)?;
            set_modes(&step.output, 0o755, Some(0o644)).map_err(failed)?;
        }
        let (output, cost) = self.start(step)?;
        let notes = match self.check(step, &output, cost) {
            Ok(notes) => notes,
            Err(failure) => {
                clear()?;
                return Err(failure);
            }
        };
        remove(&cache).map_err(failed)?;
        let made = Made {
            path: step.output.clone(),
            hash: step.output_hash().map_err(failed)?,
            cost: Some(cost),
            notes,
        };
        write_record(&step.output, &key, &made).map_err(failed)?;
        eprint!("{}", made.notes);
        eprintln!("vrc: {} of `{}`: {cost}", step.name, step.crate_name);
        Ok(made)
    }

    /// Runs the compiler, with nothing of the user's environment. Only what heavy programs are started with sees that.
    fn start(&self, step: &Step) -> Result<(Output, Cost), String> {
        let _lock = if step.is_heavy() {
            Some(
                self.machine
                    .lock(&format!("vrc prove: {} of {}", step.name, step.crate_name))?,
            )
        } else {
            None
        };
        let mut line = if step.is_heavy() {
            self.machine.wrapper()?
        } else {
            Vec::new()
        };
        wait_for_memory(step.bytes)?;

        let report = beside(&step.output, "cost");
        let [path, compiler, output] = [&report, &self.toolchain.compiler.path, &step.output]
            .map(|path| path.display().to_string());
        let (threads, limit) = (step.threads.to_string(), (MOST_BYTES >> 20).to_string());
        let words = [
            &["/usr/bin/time", "-l", "-o", &path][..],
            &["/usr/bin/env", "-i"],
            &["/usr/sbin/taskpolicy", "-m", &limit],
            &[&compiler, step.name, "--crate-name", step.crate_name],
            &["--output", &output, "--threads", &threads],
        ];
        line.extend(words.concat().into_iter().map(str::to_string));
        line.extend(step.words.iter().map(Word::text));
        let mut command = Command::new(&line[0]);
        command.args(&line[1..]).current_dir(step.folder);
        let ended = child::output_of(&mut command)
            .map_err(|error| cannot("start", &self.toolchain.compiler.path, error))?;
        let cost = read_cost(&report);
        let _ = fs::remove_file(&report);
        let cost = cost.ok_or_else(|| {
            let said = said(&ended);
            format!(
                "the {} of `{}` was not run ({}): {said}",
                step.name, step.crate_name, ended.status
            )
        })?;
        Ok((ended, cost))
    }

    /// Gives what the compiler said, unless the step hasn't done what it should.
    fn check(&self, step: &Step, output: &Output, cost: Cost) -> Result<String, Failure> {
        let said = said(output);
        if said.contains(ENDED) {
            return Err(Failure::Other(format!(
                "something ended the {} of `{}` after {cost}. macOS does that to a step that takes more than {:.1} GB",
                step.name,
                step.crate_name,
                MOST_BYTES as f64 / 1e9
            )));
        }
        if !self.toolchain.is_current() {
            let problem = "the toolchain changed while it was used. Run this again";
            return Err(Failure::Other(problem.to_string()));
        }
        if step.inputs.is_some_and(|inputs| !inputs.are_current()) {
            let problem = format!(
                "its files changed during the step `{}`. Run this again",
                step.name
            );
            let report = Report::plain(Some(step.crate_name), problem);
            return Err(Failure::Program(vec![report]));
        }
        if !output.status.success() {
            let report = refusal(step.crate_name, &said, output);
            return Err(Failure::Program(vec![report]));
        }
        Ok(said)
    }
}

/// A path with one more part at its end.
pub fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".");
    name.push(end);
    PathBuf::from(name)
}

/// Removes a file or a folder, if it is there.
pub fn remove(path: &Path) -> io::Result<()> {
    let Some(status) = if_there(fs::symlink_metadata(path))? else {
        return Ok(());
    };
    if status.is_dir() {
        remove_tree(path)
    } else {
        fs::remove_file(path)
    }
}

/// Copies a folder to a path where nothing is. On one disk the copy shares the blocks of the first until someone writes to it.
pub fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let output = process::output(Command::new("/bin/cp").arg("-cR").arg(from).arg(to));
    let output = output.map_err(|error| cannot("copy", from, error))?;
    if !output.status.success() {
        return Err(cannot("copy", from, said(&output)));
    }
    // The folders of the store are read-only. Nobody could remove a worktree with such ones in it.
    set_modes(to, 0o755, None).map_err(|error| cannot("use", to, error))
}

/// Says who may do what with a folder and all folders in it, and with the files if there is a mode for them.
pub fn set_modes(folder: &Path, of_folders: u32, of_files: Option<u32>) -> io::Result<()> {
    // Its owner can read each folder that is made here, so the order doesn't matter.
    fs::set_permissions(folder, Permissions::from_mode(of_folders))?;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            set_modes(&entry.path(), of_folders, of_files)?;
        } else if let Some(mode) = of_files {
            fs::set_permissions(entry.path(), Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

/// The files of a folder and of those in it, by their paths from it, in order.
pub fn files_in(folder: &Path) -> io::Result<Vec<String>> {
    let (mut found, mut folders) = (Vec::new(), vec![String::new()]);
    while let Some(within) = folders.pop() {
        for entry in fs::read_dir(folder.join(&within))? {
            let entry = entry?;
            let name = entry.file_name().into_string();
            let name = name.map_err(|name| io::Error::other(format!("{name:?} isn't UTF-8")))?;
            // It may be a link.
            if fs::metadata(entry.path())?.is_dir() {
                folders.push(format!("{within}{name}/"));
            } else {
                found.push(format!("{within}{name}"));
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// The hash of a file, or of the paths and the contents in a folder.
fn tree_hash(path: &Path) -> io::Result<String> {
    if !fs::metadata(path)?.is_dir() {
        return hash(path);
    }
    let mut lines = String::new();
    for file in files_in(path)? {
        lines += &format!("{} {file}\n", hash(&path.join(&file))?);
    }
    Ok(sha256::hex(lines.as_bytes()))
}

/// The end of the name of the file beside an output that says what it took to make it. That is another time and another amount of
/// memory whenever it is made, so nothing that has to be the same then may have it: no record, no list of files and no release.
pub const TOOK: &str = "took";

/// Reads what is known of the output of a step: the key of its inputs, and what it is.
pub fn read_record(output: &Path) -> Result<Option<(String, Made)>, String> {
    let Some(record) = read_object(&beside(output, "made"))? else {
        return Ok(None);
    };
    let text = |name: &str| match record.get(name) {
        Some(Value::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let (Some(key), Some(hash), Some(notes)) = (text("key"), text("hash"), text("notes")) else {
        return Ok(None);
    };
    let number = |value: &Value, name: &str| match value.get(name) {
        Some(Value::Number(number)) => Some(*number),
        _ => None,
    };
    let cost = read_object(&beside(output, TOOK))?.and_then(|took| {
        Some(Cost {
            seconds: number(&took, "seconds")?,
            bytes: number(&took, "bytes")? as u64,
        })
    });
    let made = Made {
        path: output.to_path_buf(),
        hash,
        cost,
        notes,
    };
    Ok(Some((key, made)))
}

/// Reads a file that `write_object` has written. One that a crash has cut off is as good as none.
fn read_object(path: &Path) -> Result<Option<Value>, String> {
    let text = if_there(fs::read_to_string(path)).map_err(|error| cannot("read", path, error))?;
    Ok(text.and_then(|text| parse(&text).ok()))
}

fn write_record(output: &Path, key: &str, made: &Made) -> io::Result<()> {
    if let Some(cost) = made.cost {
        let fields = [
            ("seconds", Value::Number(cost.seconds)),
            ("bytes", Value::Number(cost.bytes as f64)),
        ];
        write_object(&beside(output, TOOK), fields)?;
    }
    let text = |text: &str| Value::Text(text.to_string());
    let fields = [
        ("key", text(key)),
        ("hash", text(&made.hash)),
        ("notes", text(&made.notes)),
    ];
    write_object(&beside(output, "made"), fields)
}

fn write_object<const N: usize>(path: &Path, fields: [(&str, Value); N]) -> io::Result<()> {
    let fields = fields.map(|(name, value)| (name.to_string(), value));
    fs::write(path, format!("{}\n", Value::Object(fields.into())))
}

/// Reads the report of `/usr/bin/time -l`.
fn read_cost(report: &Path) -> Option<Cost> {
    let text = fs::read_to_string(report).ok()?;
    let before = |end: &str| {
        let own = text
            .lines()
            .find_map(|line| line.trim_end().strip_suffix(end))?;
        own.trim().parse::<u64>().ok()
    };
    Some(Cost {
        seconds: text.split_whitespace().next()?.parse().ok()?,
        bytes: before("maximum resident set size")?.max(before("peak memory footprint")?),
    })
}
