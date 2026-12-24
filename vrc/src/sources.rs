//! The files that a crate may be compiled from.
//!
//! The compiler doesn't say which files it has read. But it reads none outside the folder of the crate's root module, whatever a
//! `#[path]` or an `include_str!` says (`within` in `compiler/driver/src/modules/paths.rt`). So all files of that folder count.

use crate::files::{Stamps, cannot, if_there};
use crate::json::Value;
use std::fmt::Write;
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use translate::sha256;

/// More than any crate has. A folder with more holds other things than sources, and to hash those would take long each time.
const MOST_FILES: usize = 100_000;
const MOST_BYTES: u64 = 1 << 30;

/// The files of a crate as they were at one moment.
pub struct Sources {
    /// The hash of the paths and the contents, with the paths from the folder
    pub hash: String,
    /// How large the files are together
    pub bytes: u64,
    stamps: Stamps,
}

/// A walk through a folder.
struct Walk<'a> {
    /// What this build writes, which is no source even if it is in the folder
    outputs: &'a [PathBuf],
    /// A line for each file, with its hash and its path
    lines: String,
    count: usize,
    bytes: u64,
    stamps: Stamps,
    /// The folders that this one is in. A link can lead back to one of them.
    around: Vec<(u64, u64)>,
}

/// Reads the files of the crate that has its root module at this path of a folder. Leaves out what the build writes itself, given
/// by the paths that the system has for it.
///
/// # Errors
///
/// If a file can't be read, or if there is far more in the folder than a crate has.
pub fn read(folder: &Path, root: &str, outputs: &[PathBuf]) -> Result<Sources, String> {
    // As the compiler finds it.
    let top = root.rsplit_once('/').map_or(".", |(top, _)| top);
    let place = folder.join(top);
    let place = place
        .canonicalize()
        .map_err(|error| cannot("read", &place, error))?;
    let mut walk = Walk {
        outputs,
        lines: String::new(),
        count: 0,
        bytes: 0,
        stamps: Stamps::default(),
        around: Vec::new(),
    };
    let status = fs::metadata(&place).map_err(|error| cannot("read", &place, error))?;
    walk.folder(&place, "", &status)?;
    Ok(Sources {
        hash: sha256::hex(walk.lines.as_bytes()),
        bytes: walk.bytes,
        stamps: walk.stamps,
    })
}

impl Sources {
    /// Whether nothing has written to the files since they were read, and none was added or removed.
    pub fn are_current(&self) -> bool {
        self.stamps.are_current()
    }
}

impl Walk<'_> {
    /// Adds what is in a folder. `path` is its path from the first one, with a slash at the end.
    fn folder(&mut self, folder: &Path, path: &str, status: &Metadata) -> Result<(), String> {
        let place = (status.dev(), status.ino());
        if self.around.contains(&place) {
            return Ok(());
        }
        self.around.push(place);
        self.stamps.add(folder.to_path_buf(), status);
        // Something may remove it just now, or a file below. Then the times of the folder that it was in tell that later.
        let names = if_there(names_in(folder)).map_err(|error| cannot("read", folder, error))?;
        for name in names.unwrap_or_default() {
            let full = folder.join(&name);
            // The compiler follows links too. One that leads nowhere is no file for it.
            let status = if_there(fs::metadata(&full));
            let Some(status) = status.map_err(|error| cannot("read", &full, error))? else {
                continue;
            };
            if self.outputs.contains(&full) {
                continue;
            }
            let path = format!("{path}{name}");
            if status.is_dir() {
                self.folder(&full, &format!("{path}/"), &status)?;
            } else if status.is_file() {
                self.file(full, path, &status)?;
            }
        }
        self.around.pop();
        Ok(())
    }

    fn file(&mut self, full: PathBuf, path: String, status: &Metadata) -> Result<(), String> {
        self.count += 1;
        self.bytes += status.len();
        if self.count > MOST_FILES || self.bytes > MOST_BYTES {
            return Err(format!(
                "the folder of a crate's root module has more than {MOST_FILES} files or {} GiB, up to {}. The compiler may \
                 read any of them, so all are hashed. Put the root module into a folder of its own, like `src`",
                MOST_BYTES >> 30,
                full.display()
            ));
        }
        let bytes = if_there(fs::read(&full)).map_err(|error| cannot("read", &full, error))?;
        let Some(bytes) = bytes else {
            return Ok(());
        };
        // Quotes tell where a path ends, whatever it has in it.
        writeln!(self.lines, "{} {}", sha256::hex(&bytes), Value::Text(path))
            .expect("a string takes any text");
        self.stamps.add(full, status);
        Ok(())
    }
}

/// The names of what is in a folder, in order. No source can name a file whose name isn't UTF-8, so those are left out.
fn names_in(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        names.extend(entry?.file_name().into_string().ok());
    }
    names.sort_unstable();
    Ok(names)
}
