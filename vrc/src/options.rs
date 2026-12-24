//! Reads the command lines of the commands.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::thread::available_parallelism;

/// The options that every command has that reads a manifest. The first one has no value.
const JSON: &str = "--json";
const MANIFEST: &str = "--manifest";
const JOBS: &str = "--jobs";
const STORE: &str = "--store";

/// The words of a command line. Each is an option that the command knows, and is there once.
pub struct Words {
    flags: Vec<String>,
    values: Vec<(String, String)>,
    /// What follows `--`
    rest: Vec<String>,
}

/// What a command line asks for that names a program.
pub struct Common {
    /// The path of the `vrc.json`
    pub manifest: PathBuf,
    /// How many threads and processes work at once
    pub jobs: NonZeroUsize,
    /// The folder of the store
    pub store: PathBuf,
    /// The home folder of the user
    pub home: String,
    /// Whether another program reads what is wrong
    pub is_json: bool,
}

impl Words {
    /// Reads the words of a command that has these options. Those of the first list have no value. Only a command that starts
    /// a program takes words after `--`.
    ///
    /// # Errors
    ///
    /// If a word isn't one of these options, is there twice or lacks its value.
    pub fn read(
        words: &[String],
        flags: &[&str],
        options: &[&str],
        has_rest: bool,
    ) -> Result<Self, String> {
        let mut read = Words {
            flags: Vec::new(),
            values: Vec::new(),
            rest: Vec::new(),
        };
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if word == "--" && has_rest {
                read.rest = words.by_ref().cloned().collect();
                break;
            }
            if read.has(word) || read.value(word).is_some() {
                return Err(format!("`{word}` is given twice"));
            }
            if flags.contains(&word.as_str()) {
                read.flags.push(word.clone());
            } else if options.contains(&word.as_str()) {
                let value = words
                    .next()
                    .ok_or_else(|| format!("`{word}` needs a value"))?;
                read.values.push((word.clone(), value.clone()));
            } else {
                return Err(format!("there is no option `{word}`"));
            }
        }
        Ok(read)
    }

    /// Whether an option is there that has no value.
    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|own| own == flag)
    }

    /// The value of an option.
    pub fn value(&self, option: &str) -> Option<&str> {
        let own = self.values.iter().find(|(own, _)| own == option)?;
        Some(&own.1)
    }

    /// The words after `--`.
    pub fn into_rest(self) -> Vec<String> {
        self.rest
    }
}

impl Common {
    /// What these options are.
    pub const USAGE: &str = "\
options of `check`, `build`, `run`, `test` and `prove`:
  --manifest FILE  the program (default: vrc.json)
  --jobs COUNT     how many threads and processes work at once (default, and at most: one for each core)
  --json           write each error as a line of JSON to the standard output
  --store FOLDER   where to keep what was compiled (default: ~/.cache/vega/rattle-store)";

    /// The names of these options that have no value.
    pub const FLAGS: [&str; 1] = [JSON];

    /// The names of the others.
    pub const OPTIONS: [&str; 3] = [MANIFEST, JOBS, STORE];

    /// Takes these options from a command line.
    ///
    /// # Errors
    ///
    /// If one has a wrong value.
    pub fn of(words: &Words) -> Result<Self, String> {
        let home = home()?;
        Ok(Common {
            manifest: PathBuf::from(words.value(MANIFEST).unwrap_or("vrc.json")),
            jobs: jobs(words.value(JOBS))?,
            store: store(words, &home),
            home,
            is_json: words.has(JSON),
        })
    }
}

/// The home folder of the user.
///
/// # Errors
///
/// If no variable says where it is.
pub fn home() -> Result<String, String> {
    std::env::var("HOME").map_err(|error| format!("the variable HOME gives no folder: {error}"))
}

/// The folder of the store: the one that a command line names, or the one that all worktrees share.
pub fn store(words: &Words, home: &str) -> PathBuf {
    let usual = || Path::new(home).join(".cache/vega/rattle-store");
    words.value(STORE).map_or_else(usual, PathBuf::from)
}

/// More threads than there are cores would only take memory.
fn jobs(asked: Option<&str>) -> Result<NonZeroUsize, String> {
    let cores =
        available_parallelism().map_err(|error| format!("can't count the cores: {error}"))?;
    let Some(asked) = asked else {
        return Ok(cores);
    };
    let number: Option<NonZeroUsize> = asked.parse().ok();
    let number =
        number.ok_or_else(|| format!("`{JOBS}` needs a number that isn't 0, not `{asked}`"))?;
    Ok(number.min(cores))
}
