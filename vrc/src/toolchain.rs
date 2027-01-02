//! The folder with all that programs are built with. `chain/toolchain.ts` makes it for whoever works on the compiler, and
//! `chain/release.ts` for all others.

use crate::files::{Stamps, cannot, hash};
use crate::manifest::STANDARD_LIBRARY;
use crate::pins::{OPTIONAL, Release};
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
    /// Whether somebody works on it, so that nothing says what its files have to be
    pub is_development: bool,
    stamps: Stamps,
}

/// The path of the compiler in a toolchain.
const COMPILER: &str = "bin/rattle";

impl Toolchain {
    /// Reads the toolchain that this program is in the `bin` of.
    ///
    /// # Errors
    ///
    /// If it is in none, if something can't be read, or if a released one isn't as it was made.
    pub fn own(home: &str, threads: NonZeroUsize) -> Result<Self, String> {
        let program = std::env::current_exe().and_then(|path| path.canonicalize());
        let program = program.map_err(|error| format!("can't find this program: {error}"))?;
        let folder = program.parent().and_then(Path::parent);
        let folder = folder.ok_or_else(|| format!("{} is in no folder", program.display()))?;
        Self::read(folder, home, threads)
    }

    /// Reads the toolchain in a folder. Apple's tools for a released one are in this home folder.
    ///
    /// # Errors
    ///
    /// If there is none, if something can't be read, or if a released one isn't as it was made.
    pub fn read(folder: &Path, home: &str, threads: NonZeroUsize) -> Result<Self, String> {
        let compiler = folder.join(COMPILER);
        if !compiler.exists() {
            return Err(format!(
                "there is no {}. This program has to be in the `bin` of a toolchain. To make that of a worktree, run: \
                 node chain/patched.ts",
                compiler.display()
            ));
        }
        let release = Release::of(folder, translate::VARIANT, home)?;
        let runtime = runtime_objects(&folder.join("runtime"))?;
        let kinds = ["interface", "codegen-interface"];
        let interfaces = STANDARD_LIBRARY
            .iter()
            .flat_map(|name| kinds.map(|kind| format!("library/{name}.{kind}")));
        let mut files: Vec<String> = [COMPILER.to_string()]
            .into_iter()
            .chain(interfaces)
            .collect();
        let needed = files.len();
        if let Some(release) = &release {
            // What is there but not in the list would be used as well.
            let objects = runtime.iter().filter_map(|path| path.file_name()?.to_str());
            let objects = objects.map(|name| format!("runtime/{name}"));
            let optional = OPTIONAL
                .into_iter()
                .filter(|path| folder.join(path).exists());
            let listed = release.used().map(str::to_string);
            for path in listed.chain(objects).chain(optional.map(str::to_string)) {
                if !files.contains(&path) {
                    files.push(path);
                }
            }
        }
        let mut stamps = Stamps::default();
        for file in &files {
            // This program runs already, and the only one that it starts from there is the compiler.
            if file.starts_with("bin/") && file != COMPILER {
                continue;
            }
            let path = folder.join(file);
            let status = fs::metadata(&path).map_err(|error| cannot("read", &path, error))?;
            stamps.add(path, &status);
        }
        let hashed = map(&files, threads, |file| {
            let path = folder.join(file);
            let hash = hash(&path).map_err(|error| cannot("read", &path, error))?;
            if let Some(release) = &release {
                release.check(file, &hash)?;
            }
            Ok(Hashed { path, hash })
        });
        let hashed = hashed.into_iter().collect::<Result<Vec<_>, String>>()?;
        let mut hashed = hashed.into_iter().take(needed);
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
                .map(|name| folder.join(format!("library/{name}.bodies")))
                .collect(),
            runtime,
            harness: folder.join("harness"),
            is_development: release.is_none(),
            stamps,
        })
    }

    /// Whether nothing has written to the compiler and to the library's interfaces since they were read, nor to any other file
    /// of a released toolchain that is still to be used.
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
