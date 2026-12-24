//! Shares this computer's memory with all else that needs much of it, by the rules of `chain/lib/heavy.ts`.
//!
//! Work that takes more than 5 GB runs one at a time. Whoever does it has a lock, which is a symbolic link whose target is
//! `PID|START|WHAT`. START is when the process of the owner started, in seconds since 1970, so a later process with the same
//! number isn't taken for the owner. Then it waits until there is memory. A computer can also name a program that heavy ones are started
//! with, in `~/.vega/heavy-wrapper.json`, to make them wait for other large work.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::thread::sleep;
use std::time::Duration;
use vrc::files::{cannot, if_there};
use vrc::json::{self, Value};
use vrc::process::output;

/// How long to wait between two looks at what is waited for.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// How many programs are named when memory is short.
const NAMED_PROGRAMS: usize = 5;

/// The shared places of this computer.
pub struct Machine {
    lock: PathBuf,
    /// The file that says what heavy programs are started with, if this computer has one
    wrapper: PathBuf,
}

/// The lock of heavy work. It is free again once this is gone.
pub struct HeavyLock {
    path: PathBuf,
    /// What this process wrote into it
    own: String,
}

impl Machine {
    /// The places in the home folder of a user.
    pub fn of(home: &str) -> Self {
        Machine {
            lock: Path::new(home).join(".cache/vega/heavy.lock"),
            wrapper: Path::new(home).join(".vega/heavy-wrapper.json"),
        }
    }

    /// Waits until no other heavy work runs, and takes the lock.
    pub fn lock(&self, what: &str) -> Result<HeavyLock, String> {
        let path = &self.lock;
        let failed = |error| cannot("take", path, error);
        fs::create_dir_all(path.parent().expect("it is in a folder")).map_err(failed)?;
        let start = start_of(process::id())?.ok_or("this process has no start")?;
        let own = format!("{}|{start}|{what}", process::id());
        let mut said = String::new();
        loop {
            match symlink(&own, path) {
                Ok(()) => {
                    return Ok(HeavyLock {
                        path: path.clone(),
                        own,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failed(error)),
            }
            let Some(owner) = owner_of(path).map_err(failed)? else {
                continue;
            };
            let Some(process) = running_owner(&owner)? else {
                eprintln!(
                    "vrc: the owner of {} is gone, so this takes it over: {owner}",
                    path.display()
                );
                remove_left(path, &owner)?;
                continue;
            };
            if ancestors()?.contains(&process) {
                return Err(format!(
                    "{} is held by a process that has started this one, so this would wait forever: {owner}. Start \
                     `vrc prove` without the lock, since it takes that itself",
                    path.display()
                ));
            }
            if said != owner {
                eprintln!(
                    "vrc: waiting for {}, which this has: {owner}",
                    path.display()
                );
                said = owner;
            }
            sleep(LOOK_AGAIN);
        }
    }

    /// The start of a command line for a heavy program: a program of this computer and its arguments, or nothing.
    pub fn wrapper(&self) -> Result<Vec<String>, String> {
        let path = &self.wrapper;
        let text =
            if_there(fs::read_to_string(path)).map_err(|error| cannot("read", path, error))?;
        let Some(text) = text else {
            return Ok(Vec::new());
        };
        let words = match json::parse(&text) {
            Ok(Value::List(words)) => words,
            _ => Vec::new(),
        };
        let words: Option<Vec<String>> = words
            .into_iter()
            .map(|word| match word {
                Value::Text(word) => Some(word),
                _ => None,
            })
            .collect();
        let words = words
            .filter(|words| {
                words
                    .first()
                    .is_some_and(|word| Path::new(word).is_absolute())
            })
            .ok_or_else(|| {
                format!(
                    "{} must be a list of words that starts with the absolute path of a program",
                    path.display()
                )
            })?;
        let mut probe = Command::new(&words[0]);
        probe.args(&words[1..]).arg("/usr/bin/true");
        if !output(&mut probe).is_ok_and(|output| output.status.success()) {
            return Err(format!(
                "what heavy programs are started with can't start one: {}",
                words.join(" ")
            ));
        }
        Ok(words)
    }
}

impl Drop for HeavyLock {
    fn drop(&mut self) {
        // Someone may have removed it by hand, and it may be another's by now.
        if matches!(owner_of(&self.path), Ok(Some(owner)) if owner == self.own) {
            // If this fails, the next one sees that the owner is gone.
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Waits until programs could get this much memory. Says once which have the most.
pub fn wait_for_memory(bytes: u64) -> Result<(), String> {
    let mut is_said = false;
    while available_bytes()? < bytes {
        if !is_said {
            let wanted = bytes as f64 / 1e9;
            eprintln!(
                "vrc: waiting for {wanted:.1} GB of memory. These have the most:\n{}",
                largest_programs()?
            );
            is_said = true;
        }
        sleep(LOOK_AGAIN);
    }
    Ok(())
}

/// How much memory programs could still get: pages that are free, and pages that macOS can take back.
fn available_bytes() -> Result<u64, String> {
    let text = output_of(&mut Command::new("vm_stat"))?;
    let number = |text: &str| text.trim().trim_end_matches('.').parse::<u64>().ok();
    let size = text
        .split_once("page size of ")
        .and_then(|(_, rest)| number(rest.split_once(' ')?.0));
    let pages = ["free", "inactive", "purgeable", "speculative"].map(|kind| {
        let name = format!("Pages {kind}:");
        number(text.lines().find_map(|line| line.strip_prefix(&name))?)
    });
    let pages: Option<u64> = pages.into_iter().sum();
    let bytes = size.zip(pages).map(|(size, pages)| size * pages);
    bytes.ok_or_else(|| format!("vm_stat gave no counts: {text}"))
}

fn largest_programs() -> Result<String, String> {
    let text = output_of(Command::new("/bin/ps").args(["-Amo", "rss=,pid=,comm="]))?;
    let line = |line: &str| {
        let (kilobytes, rest) = line.trim_start().split_once(' ')?;
        let gigabytes = kilobytes.parse::<f64>().ok()? * 1024.0 / 1e9;
        Some(format!("  {gigabytes:.1} GB: {}", rest.trim()))
    };
    let lines: Vec<String> = text.lines().take(NAMED_PROGRAMS).filter_map(line).collect();
    Ok(lines.join("\n"))
}

/// What the lock says, or nothing if nobody has it.
fn owner_of(lock: &Path) -> io::Result<Option<String>> {
    let target = if_there(fs::read_link(lock))?;
    Ok(target.map(|target| target.to_string_lossy().into_owned()))
}

/// The process that has the lock, unless it has ended.
fn running_owner(owner: &str) -> Result<Option<u32>, String> {
    let mut parts = owner.split('|');
    let process = parts.next().and_then(|it| it.parse::<u32>().ok());
    let since = parts.next().and_then(|it| it.parse::<i64>().ok());
    let (Some(process), Some(since)) = (process, since) else {
        return Err(format!(
            "the lock of heavy work names no process and start: {owner}"
        ));
    };
    Ok(start_of(process)?
        .filter(|start| *start <= since)
        .map(|_| process))
}

/// Removes the lock of an owner that is gone, if it is still there. Of several that see it at once, a slow one must not remove
/// the lock that a fast one has taken since, so they look and remove one after the other.
fn remove_left(lock: &Path, owner: &str) -> Result<(), String> {
    let clearing = format!("{}.clearing", lock.display());
    let script = "[ \"$(readlink \"$1\")\" != \"$2\" ] || rm \"$1\"";
    let mut command = Command::new("/usr/bin/lockf");
    command.args(["-k", &clearing, "/bin/sh", "-c", script, "sh"]);
    output_of(command.arg(lock).arg(owner)).map(|_| ())
}

/// When a process started, in seconds since 1970, or nothing if it has ended.
fn start_of(process: u32) -> Result<Option<i64>, String> {
    let Some(text) = about(process, "stat=,lstart=")? else {
        return Ok(None);
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    // One that has ended stays in the list as a Z until its parent asks how.
    if words.first().is_some_and(|state| state.starts_with('Z')) {
        return Ok(None);
    }
    let start = seconds_of(words.get(1..).unwrap_or_default());
    start
        .map(Some)
        .ok_or_else(|| format!("ps gave no start: {text}"))
}

/// The processes that this one was started by, one by the other.
fn ancestors() -> Result<Vec<u32>, String> {
    let mut found = Vec::new();
    let mut next = Some(process::id());
    while let Some(process) = next {
        let parent = about(process, "ppid=")?;
        next = parent
            .and_then(|parent| parent.trim().parse().ok())
            .filter(|parent| *parent > 1);
        found.extend(next);
    }
    Ok(found)
}

/// What `ps` says of a process, or nothing if there is none.
fn about(process: u32, what: &str) -> Result<Option<String>, String> {
    let mut command = Command::new("/bin/ps");
    command.env("LC_ALL", "C").env("TZ", "UTC");
    command.args(["-o", what, "-p", &process.to_string()]);
    let output = output(&mut command).map_err(|error| format!("can't start ps: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    Ok(Some(text).filter(|text| !text.trim().is_empty()))
}

/// The seconds since 1970 of a time like `Wed Dec 23 12:38:10 2026`, which is that of Greenwich.
fn seconds_of(words: &[&str]) -> Option<i64> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let [_, month, day, time, year] = words else {
        return None;
    };
    let month = MONTHS.find(month)? as i64 / 3 + 1;
    let [day, year] = [day, year].map(|it| it.parse::<i64>().ok());
    let (day, year) = (day?, year?);
    let mut clock = time.split(':').map(|it| it.parse::<i64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    // The years start in March here, so that the day that only some have is the last of its year.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 1;
    const DAYS_TO_1970: i64 = 719_468;
    Some((((days - DAYS_TO_1970) * 24 + hour) * 60 + minute) * 60 + second)
}

/// The output of a program that must not fail.
fn output_of(command: &mut Command) -> Result<String, String> {
    let output = output(command).map_err(|error| format!("can't start {command:?}: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(format!("{command:?} failed ({}): {said}", output.status))
}

#[cfg(test)]
mod tests {
    use super::seconds_of;

    #[test]
    fn prove_reads_when_a_process_started() {
        // What `date -u -j -f '%a %b %d %T %Y' TIME +%s` gives.
        let times = [
            ("Thu Jan  1 00:00:00 1970", 0),
            ("Thu Feb 29 23:59:59 2024", 1_709_251_199),
            ("Fri Mar  1 00:00:00 2024", 1_709_251_200),
            ("Sun Dec 31 12:00:01 2023", 1_704_024_001),
            ("Wed Dec 23 12:49:19 2026", 1_798_030_159),
        ];
        for (time, seconds) in times {
            let words: Vec<&str> = time.split_whitespace().collect();
            assert_eq!(seconds_of(&words), Some(seconds), "{time}");
        }
        for time in [
            "",
            "Wed Dec 23 2026",
            "Wed Dec 23 12:49 2026",
            "Wed Foo 23 12:49:19 2026",
        ] {
            let words: Vec<&str> = time.split_whitespace().collect();
            assert_eq!(seconds_of(&words), None, "{time}");
        }
    }
}
