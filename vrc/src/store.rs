//! What was compiled before, by the hash of all that decides it. All worktrees share it.
//!
//! An entry is the folder `KIND/KEY/`, and never changes. The name of each file in it starts with the hash of its bytes, so
//! that a file that a crash has damaged is told from a right one. `running/PID-START/` is the folder that a run works in. What a
//! run uses it first links to that folder, where nobody takes it away.

pub mod clean;

use crate::files::{hash, if_there, open_lock};
use std::fs::{self, DirEntry, File, FileTimes, Permissions, TryLockError};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The folder of the runs, beside those of the kinds.
pub(crate) const RUNNING: &str = "running";

/// A run holds this lock while it makes its folder and looks at the others. So none sees one that is half made.
const GATE: &str = "gate";

/// A run holds this lock in its folder until it ends, however that happens.
const LOCK: &str = "lock";

const READ_ONLY: u32 = 0o444;
const OWNER_WRITES: u32 = 0o200;

/// What is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What a crate is to those that use it: its `.rti` and its `.rtc`
    Interfaces,
    /// The MIR of a crate, and what that leaves out of its functions
    Bodies,
    /// The list of a crate's tests
    Tests,
    /// A module that clang has compiled
    Objects,
}

impl Kind {
    fn folder(self) -> &'static str {
        match self {
            Kind::Interfaces => "interfaces",
            Kind::Bodies => "bodies",
            Kind::Tests => "tests",
            Kind::Objects => "objects",
        }
    }
}

/// One run of `vrc` that uses the store. Its folder goes when it ends.
pub struct Run {
    store: PathBuf,
    folder: PathBuf,
    /// When the first of the runs started that hadn't ended when this one did start
    earliest: SystemTime,
    /// How many paths this run has made up
    count: AtomicUsize,
    _lock: File,
}

impl Run {
    /// Starts a run in a store, which it makes if there is none. It takes away what runs have left that were killed.
    ///
    /// # Errors
    ///
    /// If something can't be read or written.
    pub fn start(store: &Path) -> io::Result<Self> {
        let running = store.join(RUNNING);
        fs::create_dir_all(&running)?;
        // The names of the paths in here go into no output, but the commands that use them run in other folders.
        let running = running.canonicalize()?;
        let store = store.canonicalize()?;
        let gate = open_lock(&running.join(GATE))?;
        gate.lock()?;
        let (starts, left) = other_runs(&running)?;
        let start = since_1970(SystemTime::now());
        let folder = running.join(format!("{}-{}", process::id(), start.as_nanos()));
        fs::create_dir(&folder)?;
        let lock = open_lock(&folder.join(LOCK))?;
        lock.lock()?;
        let run = Run {
            store,
            folder,
            earliest: UNIX_EPOCH + starts.into_iter().fold(start, Duration::min),
            count: AtomicUsize::new(0),
            _lock: lock,
        };
        let taken = left.iter().map(|folder| run.take_away(folder));
        let taken: Vec<Option<PathBuf>> = taken.collect::<io::Result<_>>()?;
        drop(gate);
        taken.iter().flatten().try_for_each(|it| remove_tree(it))?;
        Ok(run)
    }

    /// The folder of the store.
    pub fn store(&self) -> &Path {
        &self.store
    }

    /// The folder of this run.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Makes a folder in the one of this run.
    ///
    /// # Errors
    ///
    /// If it can't be made.
    pub fn make_folder(&self, name: &str) -> io::Result<PathBuf> {
        let folder = self.folder.join(name);
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    /// When the first of the runs started that may still use the store. What was used since then may be in use.
    pub fn earliest(&self) -> SystemTime {
        self.earliest
    }

    /// Finds an entry, links its files to these paths in this run's folder, and gives their hashes. The extension of a path
    /// tells which file goes there. There is no entry if any of its files is missing or damaged. Then nothing is at these paths,
    /// so that whoever makes the files can write there.
    ///
    /// # Errors
    ///
    /// If something can't be read or written.
    pub fn find(&self, kind: Kind, key: &str, files: &[&Path]) -> io::Result<Option<Vec<String>>> {
        let clear = || {
            let mut files = files.iter();
            files.try_for_each(|file| if_there(fs::remove_file(file)).map(|_| ()))
        };
        clear()?;
        let hashes = link_whole(&self.entry(kind, key), files)?;
        if hashes.is_none() {
            clear()?;
        }
        Ok(hashes)
    }

    /// Stores these files of this run's folder as an entry, and gives their hashes. If someone else has stored the same, that stays,
    /// so that nobody misses it for a moment. One that is damaged is replaced.
    ///
    /// # Errors
    ///
    /// If something can't be read or written.
    pub fn put(&self, kind: Kind, key: &str, files: &[&Path]) -> io::Result<Vec<String>> {
        let new = self.new_path();
        fs::create_dir(&new)?;
        let (mut hashes, mut names) = (Vec::new(), Vec::new());
        for file in files {
            fs::set_permissions(file, Permissions::from_mode(READ_ONLY))?;
            let hash = hash(file)?;
            let end = extension(file).expect("each file that is stored has an extension");
            let name = format!("{hash}.{end}");
            fs::hard_link(file, new.join(&name))?;
            hashes.push(hash);
            names.push(name);
        }
        let entry = self.entry(kind, key);
        fs::create_dir_all(self.store.join(kind.folder()))?;
        while let Err(error) = fs::rename(&new, &entry) {
            if error.kind() != io::ErrorKind::DirectoryNotEmpty {
                return Err(error);
            }
            let is_whole = |(name, wanted): (&String, &String)| {
                hash(&entry.join(name)).is_ok_and(|found| found == *wanted)
            };
            if names.iter().zip(&hashes).all(is_whole) && if_there(note_use(&entry))?.is_some() {
                remove_tree(&new)?;
                break;
            }
            if let Some(other) = self.take_away(&entry)? {
                remove_tree(&other)?;
            }
        }
        Ok(hashes)
    }

    /// Moves a folder of the store to this run's own, so that nobody finds a part of it while it is removed. Gives where it is,
    /// or nothing if it is gone already.
    pub(crate) fn take_away(&self, folder: &Path) -> io::Result<Option<PathBuf>> {
        let place = self.new_path();
        if if_there(allow_writing(folder))?.is_none() {
            return Ok(None);
        }
        let moved = if_there(fs::rename(folder, &place))?;
        Ok(moved.map(|()| place))
    }

    fn entry(&self, kind: Kind, key: &str) -> PathBuf {
        self.store.join(kind.folder()).join(key)
    }

    fn new_path(&self) -> PathBuf {
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        self.folder.join(format!("taken-{number}"))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Whatever can't be removed now is what a run that was killed leaves, which the next one removes.
        let _ = remove_tree(&self.folder);
    }
}

/// When each of the other runs started that haven't ended, and the folders of those that have.
fn other_runs(running: &Path) -> io::Result<(Vec<Duration>, Vec<PathBuf>)> {
    let (mut starts, mut left) = (Vec::new(), Vec::new());
    for folder in fs::read_dir(running)? {
        let folder = folder?;
        // The other files are the gate, and what the Finder leaves in each folder that it shows.
        if !folder.file_type()?.is_dir() {
            continue;
        }
        let lock = if_there(File::open(folder.path().join(LOCK)))?;
        match lock.map(|lock| lock.try_lock()) {
            Some(Err(TryLockError::WouldBlock)) => starts.push(start_of(&folder)?),
            Some(Err(TryLockError::Error(error))) => return Err(error),
            // Without a lock, it was being removed.
            Some(Ok(())) | None => left.push(folder.path()),
        }
    }
    Ok((starts, left))
}

fn start_of(run: &DirEntry) -> io::Result<Duration> {
    let name = run.file_name();
    let start = name.to_str().and_then(|name| name.split_once('-'));
    let start = start.and_then(|(_, start)| start.parse().ok());
    start.map(Duration::from_nanos).ok_or_else(|| {
        let problem = format!("{} is no folder of a run", run.path().display());
        io::Error::other(problem)
    })
}

fn since_1970(time: SystemTime) -> Duration {
    time.duration_since(UNIX_EPOCH)
        .expect("the clock is past 1970")
}

/// Links the files of an entry to these paths and gives their hashes, unless one of them is missing or damaged.
fn link_whole(entry: &Path, files: &[&Path]) -> io::Result<Option<Vec<String>>> {
    // First of all, so that nobody who cleans up meanwhile takes it for unused.
    if if_there(note_use(entry))?.is_none() {
        return Ok(None);
    }
    let Some(names) = if_there(names_in(entry))? else {
        return Ok(None);
    };
    let mut hashes = Vec::with_capacity(files.len());
    for file in files {
        let is_own = |name: &&String| extension(Path::new(name)) == extension(file);
        let Some(name) = names.iter().find(is_own) else {
            return Ok(None);
        };
        if if_there(fs::hard_link(entry.join(name), file))?.is_none() {
            return Ok(None);
        }
        let hash = hash(file)?;
        if !name.starts_with(&hash) {
            return Ok(None);
        }
        hashes.push(hash);
    }
    Ok(Some(hashes))
}

/// Sets the time at which an entry was used last to now.
fn note_use(entry: &Path) -> io::Result<()> {
    File::open(entry)?.set_times(FileTimes::new().set_modified(SystemTime::now()))
}

fn names_in(folder: &Path) -> io::Result<Vec<String>> {
    let name = |entry: io::Result<DirEntry>| Ok(entry?.file_name().to_string_lossy().into_owned());
    fs::read_dir(folder)?.map(name).collect()
}

fn extension(path: &Path) -> Option<&str> {
    path.extension()?.to_str()
}

fn allow_writing(folder: &Path) -> io::Result<()> {
    let mode = fs::symlink_metadata(folder)?.permissions().mode();
    fs::set_permissions(folder, Permissions::from_mode(mode | OWNER_WRITES))
}

/// Removes a folder and all in it, also folders that are read-only. It is no error if someone else removes it too.
///
/// # Errors
///
/// If something in it can't be removed.
pub fn remove_tree(folder: &Path) -> io::Result<()> {
    loop {
        if_there(allow_writing(folder))?;
        let Some(entries) = if_there(fs::read_dir(folder))? else {
            return Ok(());
        };
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                remove_tree(&entry.path())?;
            } else {
                if_there(fs::remove_file(entry.path()))?;
            }
        }
        match if_there(fs::remove_dir(folder)) {
            // The programs that a killed run has started still write here, each until its own file is done.
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
            outcome => return outcome.map(|_| ()),
        }
    }
}
