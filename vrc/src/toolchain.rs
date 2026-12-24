//! The folder with all that programs are built with, which `chain/toolchain.ts` makes.

use crate::files::{Stamps, cannot, hash};
use crate::manifest::STANDARD_LIBRARY;
use crate::schedule::map;
use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// A file and the hash of its bytes.
#[derive(Clone, Debug)]
pub struct Hashed {
    /// Where the file is
    pub path: PathBuf,
    /// The SHA-256 of its bytes, as text
    pub hash: String,
}

/// What a crate is to those that use it.
#[derive(Clone, Debug)]
pub struct Interfaces {
    /// What others are checked against
    pub interface: Hashed,
    /// The layouts that the code of others needs
    pub layouts: Hashed,
}

/// A toolchain, as it was when this program started.
pub struct Toolchain {
    /// The official compiler, which runs on this computer
    pub compiler: Hashed,
    /// The interfaces of the standard library's crates, by name
    pub library: BTreeMap<&'static str, Interfaces>,
    /// The MIR of those crates, each after those that it depends on
    pub library_bodies: Vec<PathBuf>,
    /// The objects of the runtime, in order
    pub runtime: Vec<PathBuf>,
    /// The folder of the official programs that call the tests of a crate
    pub harness: PathBuf,
    stamps: Stamps,
}

impl Toolchain {
    /// Reads the toolchain that this program is in the `bin` of.
    ///
    /// # Errors
    ///
    /// If it is in none, or if something can't be read.
    pub fn own(threads: NonZeroUsize) -> Result<Self, String> {
        let program = std::env::current_exe().and_then(|path| path.canonicalize());
        let program = program.map_err(|error| format!("can't find this program: {error}"))?;
        let folder = program.parent().and_then(Path::parent);
        let folder = folder.ok_or_else(|| format!("{} is in no folder", program.display()))?;
        Self::read(folder, threads)
    }

    /// Reads the toolchain in a folder.
    ///
    /// # Errors
    ///
    /// If there is none, or if something can't be read.
    pub fn read(folder: &Path, threads: NonZeroUsize) -> Result<Self, String> {
        let library = folder.join("library");
        let file = |name: &str, kind: &str| library.join(format!("{name}.{kind}"));
        let kinds = ["interface", "codegen-interface"];
        let files = STANDARD_LIBRARY
            .iter()
            .flat_map(|name| kinds.map(|kind| file(name, kind)));
        let compiler = folder.join("bin/rattle");
        let files: Vec<PathBuf> = [compiler.clone()].into_iter().chain(files).collect();
        if !compiler.exists() {
            return Err(format!(
                "there is no {}. This program has to be in the `bin` of a toolchain. To make that of a worktree, run: \
                 node chain/patched.ts",
                compiler.display()
            ));
        }
        let mut stamps = Stamps::default();
        for path in &files {
            let status = fs::metadata(path).map_err(|error| cannot("read", path, error))?;
            stamps.add(path.clone(), &status);
        }
        let hashed = map(&files, threads, |path| {
            let hash = hash(path).map_err(|error| cannot("read", path, error))?;
            let path = path.clone();
            Ok(Hashed { path, hash })
        });
        let mut hashed = hashed
            .into_iter()
            .collect::<Result<Vec<_>, String>>()?
            .into_iter();
        let mut next = || hashed.next().expect("there is one for each file");
        let compiler = next();
        let mut both = || Interfaces {
            interface: next(),
            layouts: next(),
        };
        Ok(Toolchain {
            compiler,
            library: STANDARD_LIBRARY
                .into_iter()
                .map(|name| (name, both()))
                .collect(),
            library_bodies: STANDARD_LIBRARY
                .iter()
                .map(|name| file(name, "bodies"))
                .collect(),
            runtime: runtime_objects(&folder.join("runtime"))?,
            harness: folder.join("harness"),
            stamps,
        })
    }

    /// Whether nothing has written to the compiler and to the library's interfaces since they were read.
    pub fn is_current(&self) -> bool {
        self.stamps.are_current()
    }
}

fn runtime_objects(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let failed = |error| cannot("read", folder, error);
    let mut objects = Vec::new();
    for entry in fs::read_dir(folder).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        if path.extension().is_some_and(|extension| extension == "o") {
            objects.push(path);
        }
    }
    objects.sort_unstable();
    Ok(objects)
}
