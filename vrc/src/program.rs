//! From the MIR of all crates of a program to its executable.

use crate::compile::Failure;
use crate::link::{Inputs, install};
use crate::manifest::{Manifest, Target};
use crate::modules::{Clang, Objects};
use crate::runtime;
use crate::sanitize;
use crate::store::Run;
use crate::toolchain::Toolchain;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What makes the programs of one command.
pub struct Maker<'a> {
    clang: Clang<'a>,
    /// The MIR of the library's crates
    library: Vec<PathBuf>,
    /// What each program is linked with besides its own modules
    inputs: Inputs,
    run: &'a Run,
    jobs: NonZeroUsize,
}

/// A program or a library that was made.
pub struct Made {
    /// The file in the folder of the run. What was installed has the same bytes.
    pub program: PathBuf,
    /// Its modules
    pub objects: Objects,
    /// How long it took to link them and to put the program in its place
    pub linking: Duration,
}

impl<'a> Maker<'a> {
    /// Compiles what the programs have besides their crates: the runtime and the library, if those are other than usual, these C
    /// files that this program has in it, and those of a manifest in this folder.
    ///
    /// # Errors
    ///
    /// If something can't be compiled, read or written.
    pub fn new(
        clang: Clang<'a>,
        toolchain: &Toolchain,
        parts: &[(&str, &str)],
        manifest: &Manifest,
        folder: &Path,
        run: &'a Run,
        jobs: NonZeroUsize,
    ) -> Result<Self, Failure> {
        let compile = |parts: &[(&str, &str)]| clang.compile_parts(parts, run, "runtime", jobs);
        let (library, runtime) = match (clang.sanitizer, manifest.target) {
            (Some(_), target) => (
                sanitize::library(toolchain, target, run, jobs)?,
                compile(&[runtime::for_program(), vec![sanitize::OPTIONS]].concat())?,
            ),
            (None, Target::Aarch64Macos) => {
                (toolchain.library_bodies.clone(), toolchain.runtime.clone())
            }
            (None, Target::Aarch64Ios | Target::Aarch64IosSimulator) => (
                toolchain.library_bodies.clone(),
                compile(&runtime::for_library())?,
            ),
        };
        let mut inputs = Inputs::of(runtime);
        let parts = clang.compile_parts(parts, run, "parts", jobs)?;
        inputs.objects.extend(parts);
        clang.add_foreign(&mut inputs, &manifest.link, folder, run, jobs)?;
        Ok(Maker {
            clang,
            library,
            inputs,
            run,
            jobs,
        })
    }

    /// Makes the program whose `main` is in the crate with this name, from the MIR of its crates, and puts it where it is wanted.
    ///
    /// # Errors
    ///
    /// If something can't be translated, compiled, linked, read or written.
    pub fn make(&self, name: &str, crates: &[PathBuf], output: &Path) -> Result<Made, Failure> {
        self.make_either(name, false, crates, output)
    }

    /// Makes a static library of the crate with this name, whose `main` is C's.
    ///
    /// # Errors
    ///
    /// If something can't be translated, compiled, linked, read or written.
    pub fn make_library(
        &self,
        name: &str,
        crates: &[PathBuf],
        output: &Path,
    ) -> Result<Made, Failure> {
        self.make_either(name, true, crates, output)
    }

    fn make_either(
        &self,
        name: &str,
        is_library: bool,
        crates: &[PathBuf],
        output: &Path,
    ) -> Result<Made, Failure> {
        let bodies = [self.library.as_slice(), crates].concat();
        let (clang, run, jobs) = (&self.clang, self.run, self.jobs);
        let objects = clang.compile(name, is_library, &bodies, run, jobs)?;
        let start = Instant::now();
        let program = if is_library {
            clang.archive(name, &objects, &self.inputs, run, jobs)?
        } else {
            clang.link(name, &objects.files, &self.inputs, run, jobs)?
        };
        install(&program, output)?;
        Ok(Made {
            program,
            objects,
            linking: start.elapsed(),
        })
    }

    /// Writes the debug information of a program to a new `.dSYM` folder.
    ///
    /// # Errors
    ///
    /// If it can't be collected or written.
    pub fn write_debug_info(&self, made: &Made, folder: &Path) -> Result<(), String> {
        self.clang.write_debug_info(&made.program, self.run, folder)
    }
}
