//! Takes from the store what nobody has used for some time, and then the oldest of the rest until it is small enough.

use crate::files::if_there;
use crate::store::{RUNNING, Run, remove_tree};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// To make one of these again takes from half an hour to some hours. So the two of each kind that were used last always stay.
const COSTLY: [&str; 2] = ["antt", "proofs"];
const COSTLY_KEPT: usize = 2;

/// Files take whole blocks of this many bytes.
const BLOCK_BYTES: u64 = 512;

/// How much may stay.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How long an entry stays that nobody uses
    pub unused: Duration,
    /// How many bytes all entries may take together
    pub bytes: u64,
}

/// Some entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Amount {
    /// How many there are
    pub entries: usize,
    /// How much of the disk they take together
    pub bytes: u64,
}

/// What a store has after it was cleaned.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cleaned {
    /// What is gone
    pub removed: Amount,
    /// What is left
    pub left: Amount,
}

struct Entry {
    path: PathBuf,
    used: SystemTime,
    bytes: u64,
    /// Whether it stays even if the store is too large
    stays: bool,
}

impl Amount {
    fn add(&mut self, entry: &Entry) {
        self.entries += 1;
        self.bytes += entry.bytes;
    }
}

/// Cleans the store of a run. It leaves all that was used since the earliest run started that hasn't ended, and removes no
/// part of an entry without the rest.
///
/// # Errors
///
/// If something can't be read or removed.
pub fn clean(run: &Run, limits: Limits) -> io::Result<Cleaned> {
    let now = SystemTime::now();
    let mut entries = entries_of(run)?;
    entries.sort_by_key(|entry| entry.used);
    let mut bytes: u64 = entries.iter().map(|entry| entry.bytes).sum();
    let (mut cleaned, mut taken) = (Cleaned::default(), Vec::new());
    for entry in &entries {
        // An entry that is used from now on has a later time than this.
        let is_old = now
            .duration_since(entry.used)
            .is_ok_and(|age| age > limits.unused);
        let place = if !entry.stays && (is_old || bytes > limits.bytes) {
            take(run, entry)?
        } else {
            None
        };
        if place.is_some() {
            bytes -= entry.bytes;
            cleaned.removed.add(entry);
        } else {
            cleaned.left.add(entry);
        }
        taken.extend(place);
    }
    // It takes longer to remove them than to move them, and nobody has to wait for that.
    taken.iter().try_for_each(|folder| remove_tree(folder))?;
    Ok(cleaned)
}

/// Moves an entry away, unless someone has just used it.
fn take(run: &Run, entry: &Entry) -> io::Result<Option<PathBuf>> {
    let used = if_there(fs::metadata(&entry.path))?
        .map(|it| it.modified())
        .transpose()?;
    match used {
        Some(used) if used < run.earliest() => run.take_away(&entry.path),
        _ => Ok(None),
    }
}

/// All that is in the folders of the store, which are its kinds, but for the runs.
fn entries_of(run: &Run) -> io::Result<Vec<Entry>> {
    let mut all = Vec::new();
    for kind in folders_in(run.store())? {
        if kind.ends_with(RUNNING) {
            continue;
        }
        let mut entries = Vec::new();
        for path in folders_in(&kind)? {
            let Some(status) = if_there(fs::metadata(&path))? else {
                continue;
            };
            let used = status.modified()?;
            entries.push(Entry {
                bytes: size_of(&path, &mut HashMap::new())?,
                stays: used >= run.earliest(),
                path,
                used,
            });
        }
        if COSTLY.iter().any(|costly| kind.ends_with(costly)) {
            entries.sort_by_key(|entry| entry.used);
            // One that is only half made has a name with an extension, like `KEY.partial-PID`.
            let is_whole = |entry: &&mut Entry| entry.path.extension().is_none();
            let whole = entries.iter_mut().rev().filter(is_whole);
            whole.take(COSTLY_KEPT).for_each(|entry| entry.stays = true);
        }
        all.extend(entries);
    }
    Ok(all)
}

fn folders_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            folders.push(entry.path());
        }
    }
    Ok(folders)
}

/// How much of the disk a folder takes, with a file that is there twice counted once.
fn size_of(folder: &Path, seen: &mut HashMap<(u64, u64), ()>) -> io::Result<u64> {
    let mut bytes = 0;
    let Some(entries) = if_there(fs::read_dir(folder))? else {
        return Ok(0);
    };
    for entry in entries {
        let entry = entry?;
        let Some(status) = if_there(fs::symlink_metadata(entry.path()))? else {
            continue;
        };
        if status.is_dir() {
            bytes += size_of(&entry.path(), seen)?;
        } else if seen.insert((status.dev(), status.ino()), ()).is_none() {
            bytes += status.blocks() * BLOCK_BYTES;
        }
    }
    Ok(bytes)
}
