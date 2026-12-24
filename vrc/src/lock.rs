//! Lets only one build at a time write an output.

use crate::files::{cannot, open_lock};
use std::fs::{File, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

/// An output that no other build writes as long as this is there. The system frees it however the process ends, so what a build
/// that was killed held goes to the next one.
pub struct OutputLock {
    _file: File,
}

impl OutputLock {
    /// The file that is locked for an output. It stays there, since another build may be waiting for it.
    pub fn file_for(output: &Path) -> PathBuf {
        hidden_beside(output, "lock")
    }

    /// Takes the lock. If another build has it, tells `waiting` who, and waits until that has ended.
    ///
    /// # Errors
    ///
    /// If the file can't be locked.
    pub fn take(output: &Path, waiting: impl FnOnce(&str)) -> Result<Self, String> {
        let path = Self::file_for(output);
        let mut file = open_lock(&path).map_err(|error| cannot("open", &path, error))?;
        let locked = match file.try_lock() {
            Ok(()) => Ok(()),
            Err(TryLockError::WouldBlock) => {
                waiting(&owner_in(&mut file).map_err(|error| cannot("read", &path, error))?);
                file.lock()
            }
            Err(TryLockError::Error(error)) => Err(error),
        };
        let written = locked.and_then(|()| write_owner(&mut file));
        written.map_err(|error| cannot("lock", &path, error))?;
        Ok(OutputLock { _file: file })
    }
}

/// A file in the folder of an output that belongs to it. Its name starts with a dot, so nobody takes it for an output.
pub fn hidden_beside(output: &Path, end: &str) -> PathBuf {
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    output.with_file_name(format!(".{name}.{end}"))
}

/// Who has the lock, from the number of its process and the seconds since 1970 when it took it.
fn owner_in(file: &mut File) -> io::Result<String> {
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(match text.trim_end().split_once('|') {
        Some((process, start)) => format!("the process {process}, which took it at {start}"),
        // It has the lock, and is about to write this.
        None => "a build that has just started".to_string(),
    })
}

fn write_owner(file: &mut File) -> io::Result<()> {
    let start = SystemTime::now().duration_since(UNIX_EPOCH);
    let start = start.expect("the clock is past 1970").as_secs();
    file.set_len(0)?;
    file.rewind()?;
    writeln!(file, "{}|{start}", process::id())
}
