//! Files that decide what a build gives: what they hold, and whether they have changed since.

use std::fmt::Display;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use translate::sha256;

/// Says what couldn't be done with a path, and why.
pub fn cannot(what: &str, path: &Path, why: impl Display) -> String {
    format!("can't {what} {}: {why}", path.display())
}

/// The SHA-256 of a file's bytes, as text.
///
/// # Errors
///
/// If the file can't be read.
pub fn hash(path: &Path) -> io::Result<String> {
    sha256::hex_of(File::open(path)?)
}

/// Gives nothing in place of the error that there is no such file.
///
/// # Errors
///
/// All others.
pub fn if_there<T>(outcome: io::Result<T>) -> io::Result<Option<T>> {
    match outcome {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// What the system says of a file or a folder, which changes whenever something writes to it. No program can set the time of
/// the last change, so also a file that was changed and then put back is told from one that wasn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    place: (u64, u64),
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn of(file: &Metadata) -> Self {
        Stamp {
            place: (file.dev(), file.ino()),
            size: file.size(),
            modified: (file.mtime(), file.mtime_nsec()),
            changed: (file.ctime(), file.ctime_nsec()),
        }
    }
}

/// How some files and folders were when each was looked at.
#[derive(Default)]
pub struct Stamps(Vec<(PathBuf, Stamp)>);

impl Stamps {
    /// Looks at a file or a folder. Do this before it is read.
    pub fn add(&mut self, path: PathBuf, file: &Metadata) {
        self.0.push((path, Stamp::of(file)));
    }

    /// Whether nothing has written to any of them since.
    pub fn are_current(&self) -> bool {
        let is_same = |(path, stamp): &(PathBuf, Stamp)| {
            fs::metadata(path).is_ok_and(|file| Stamp::of(&file) == *stamp)
        };
        self.0.iter().all(is_same)
    }
}

/// Opens a file that is only there to be locked, and makes it if it isn't. The system frees the lock however its owner ends.
///
/// # Errors
///
/// If the file can neither be opened nor made.
pub fn open_lock(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}
