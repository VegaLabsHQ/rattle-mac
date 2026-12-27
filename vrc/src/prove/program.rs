//! Proves the crates of a manifest, and asks for the verdict of its program.
//!
//! All that this makes is in a folder of its own beside the manifest, with a copy of the library's proofs. A crate reads only the
//! contracts of others. So after an edit in a body, only the theorem of that crate and the verdict are made again.

use crate::prove::axioms;
use crate::prove::inputs::Inputs;
use crate::prove::library::{BESIDE_CONTRACTS, LARGE_LINES, Library, threads_for};
use crate::prove::refused::Sources;
use crate::prove::steps::{Made, Runner, Step, THEOREM, Word, option, proof_files, texts};
use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use vrc::compile::{Compiled, Failure, crate_options};
use vrc::files::{cannot, hash};
use vrc::manifest::{Crate, Manifest};
use vrc::toolchain::{Interfaces, Toolchain};

/// How much memory has to be there before each step, for a crate of up to 3,000 lines and for a larger one. The official
/// `bazel/proofs.bzl` has these numbers.
const CONTRACTS_BYTES: [u64; 2] = [1_900_000_000, 7_500_000_000];
const THEOREM_BYTES: [u64; 2] = [4_400_000_000, 12_500_000_000];
const TYPING_BYTES: [u64; 2] = [1_100_000_000, 3_500_000_000];
const VERDICT_BYTES: u64 = 5_000_000_000;

/// The proofs of a program's crates.
pub struct Proofs<'a> {
    pub manifest: &'a Manifest,
    /// The crates that are proved here and what they depend on, each after those that it depends on
    pub crates: &'a [Crate],
    /// What the front end made of them
    pub compiled: &'a Compiled,
    pub toolchain: &'a Toolchain,
    pub library: &'a Library,
    pub runner: &'a Runner<'a>,
    /// The folder of the manifest
    pub sources: &'a Path,
    /// Where the proofs go
    pub folder: &'a Path,
    /// What is written meanwhile, by the paths that the system has for it. It is no source, wherever it is.
    pub outputs: &'a [PathBuf],
    /// Whether a verdict follows, which checks `main` and the types of the program itself
    pub is_for_verdict: bool,
    pub jobs: NonZeroUsize,
}

/// A crate, and what others need of its proofs.
struct Known<'a> {
    own: &'a Crate,
    inputs: Inputs,
    /// What the crate promises. A program has none if its verdict follows.
    contracts: Option<Made>,
}

/// What the theorem of a crate rests on, without being about it.
pub struct Given {
    /// The names of the crates of the manifest whose contracts it takes
    pub crates: Vec<String>,
    /// The foreign functions whose contracts it takes
    pub functions: Vec<String>,
}

impl Proofs<'_> {
    /// Proves a crate, given the contracts of those that it uses and of the foreign functions that it calls.
    pub fn prove_one(&self, name: &str) -> Result<Given, Failure> {
        let known = self.contracts()?;
        let own = &known[name];
        self.theorem(own, &known)?;
        let mut crates = self.below(own.own);
        crates.retain(|it| known.contains_key(it.as_str()));
        Ok(Given {
            crates,
            functions: self.foreign_functions(name)?,
        })
    }

    /// Proves all crates, and has the compiler link their theorems and those of the library to the verdict of the program. Gives
    /// the file with the MIR that the verdict is for.
    pub fn verdict(&self) -> Result<Made, Failure> {
        let known = self.contracts()?;
        let program = &known[self.manifest.program.as_str()];
        let below = self.below(program.own);
        let library: Vec<_> = self.library.needed(&below).collect();

        let mut words: Vec<Word> =
            texts(crate_options(program.own, self.manifest.target)).collect();
        words.extend(self.library.logic_words(true));
        words.extend(texts(["--mir"]));
        for path in &self.manifest.axioms {
            words.extend(texts(["--axiom", path]));
        }
        let of_library = self.toolchain.library_bodies.iter().filter(|path| {
            library
                .iter()
                .any(|own| path.file_stem().is_some_and(|stem| stem == own.name))
        });
        for path in of_library.chain(&self.compiled.bodies) {
            let hash = hash(path).map_err(|error| cannot("read", path, error))?;
            words.extend(option("--bodies", path, &hash));
        }
        words.extend(library.iter().map(|own| own.theorem.word()));
        for own in self.crates {
            words.push(self.theorem(&known[own.name.as_str()], &known)?.word());
        }
        self.run(program, "verdict", words, VERDICT_BYTES)
            .map_err(|failure| self.explained(failure))
    }

    /// Adds to why there is no verdict what is known of the functions that it is about.
    fn explained(&self, failure: Failure) -> Failure {
        let Failure::Program(reports) = failure else {
            return failure;
        };
        let sources = Sources {
            folder: self.sources,
            crates: self.crates,
            outputs: self.outputs,
        };
        let explained = reports.into_iter().map(|report| sources.explain(report));
        explained
            .collect::<Result<_, _>>()
            .map_or_else(Failure::Other, Failure::Program)
    }

    /// Checks the contracts of all crates.
    fn contracts(&self) -> Result<BTreeMap<&str, Known<'_>>, Failure> {
        let mut known: BTreeMap<&str, Known> = BTreeMap::new();
        for own in self.crates {
            let inputs = Inputs::read(self.sources, &own.root, self.outputs)?;
            let mut it = Known {
                own,
                inputs,
                contracts: None,
            };
            if self.is_shared(own) {
                let mut words: Vec<Word> =
                    texts(crate_options(own, self.manifest.target)).collect();
                let library: Vec<&str> = self
                    .library
                    .needed(&self.below(own))
                    .map(|it| it.name)
                    .collect();
                if !library.is_empty() {
                    words.extend(texts(["--library-crates".to_string(), library.join(",")]));
                }
                words.extend(self.library.logic_words(false));
                words.extend(self.used(own, &known));
                words.extend(proof_files("--antt", &it.inputs.specs));
                words.extend(texts(["--untracked", &own.root]));
                it.contracts =
                    Some(self.run(&it, "contracts", words, bytes(CONTRACTS_BYTES, &it.inputs))?);
            }
            known.insert(&own.name, it);
        }
        Ok(known)
    }

    /// Checks the proofs of a crate. Gives what a verdict reads of it.
    fn theorem(&self, own: &Known, known: &BTreeMap<&str, Known>) -> Result<Made, Failure> {
        let options = || texts(crate_options(own.own, self.manifest.target));
        let sliced = || texts(own.own.sliced.then_some("--sliced"));
        let mut words: Vec<Word> = options().collect();
        words.extend(self.library.logic_words(false));
        words.extend(self.used(own.own, known));
        words.extend(
            own.contracts
                .iter()
                .flat_map(|it| option("--contracts", &it.path, &it.hash)),
        );
        for module in &own.own.unproved {
            words.extend(texts(["--unproved-module", module]));
        }
        words.extend(proof_files("--antt", &own.inputs.proofs));
        if own.contracts.is_none() {
            words.extend(proof_files("--spec", &own.inputs.specs));
        } else {
            words.extend(sliced());
        }
        words.extend(texts(["--untracked", &own.own.root]));
        let theorem = self.run(own, THEOREM, words, bytes(THEOREM_BYTES, &own.inputs))?;
        if own.contracts.is_none() {
            // The verdict checks its types.
            return Ok(theorem);
        }

        let mut words: Vec<Word> = options().collect();
        words.extend(self.library.logic_words(false));
        let below = self.below(own.own);
        let library = self.library.needed(&below).map(|it| &it.contracts);
        let crates = self.crates.iter().filter(|it| below.contains(&it.name));
        let crates = crates.filter_map(|it| known[it.name.as_str()].contracts.as_ref());
        words.extend(
            library
                .chain(crates)
                .flat_map(|it| option("--contracts", &it.path, &it.hash)),
        );
        words.push(theorem.word());
        words.extend(sliced());
        let typing = self.run(own, "typing", words, bytes(TYPING_BYTES, &own.inputs))?;
        Ok(if own.own.sliced { theorem } else { typing })
    }

    /// The options for what a crate uses directly, and for the contracts that it relies on. Those of the library are never passed
    /// on, so it needs them all.
    fn used(&self, own: &Crate, known: &BTreeMap<&str, Known>) -> Vec<Word> {
        let mut words = Vec::new();
        for name in &own.dependencies {
            let Interfaces { interface, layouts } = self.interfaces_of(name);
            words.extend(option("--interface", &interface.path, &interface.hash));
            words.extend(option("--codegen-interface", &layouts.path, &layouts.hash));
        }
        let below = self.below(own);
        let library = self.library.needed(&below).map(|it| &it.contracts);
        let direct = own
            .dependencies
            .iter()
            .filter_map(|name| known.get(name.as_str())?.contracts.as_ref());
        words.extend(
            library
                .chain(direct)
                .flat_map(|it| option("--contracts", &it.path, &it.hash)),
        );
        words
    }

    /// The functions of a crate that are foreign.
    fn foreign_functions(&self, name: &str) -> Result<Vec<String>, String> {
        let number = self.crates.iter().position(|own| own.name == name);
        let path = &self.compiled.bodies[number.expect("the crate is one of these")];
        let file = fs::read(path).map_err(|error| cannot("read", path, error))?;
        let bodies = translate::file::read(&file).map_err(|bad| cannot("read", path, bad.0))?;
        // The list also has the names by which C knows them.
        let adapters = bodies.foreign.iter();
        Ok(adapters
            .filter_map(|it| Some(it.strip_suffix("::adapter")?.to_string()))
            .collect())
    }

    fn interfaces_of(&self, name: &str) -> &Interfaces {
        match self.crates.iter().position(|own| own.name == name) {
            Some(number) => &self.compiled.interfaces[number],
            None => &self.toolchain.library[name],
        }
    }

    /// The names of all crates that one depends on, even indirectly. Those of the library stand for what is below them too.
    fn below(&self, own: &Crate) -> Vec<String> {
        let mut found = own.dependencies.clone();
        // Each crate comes after those that it depends on.
        for other in self.crates.iter().rev() {
            if found.contains(&other.name) {
                found.extend(other.dependencies.iter().cloned());
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Whether a crate is proved as one that others use, with contracts of its own and with its types checked. The program is not if
    /// its verdict follows.
    fn is_shared(&self, own: &Crate) -> bool {
        !self.is_for_verdict || self.can_be_used(own)
    }

    /// Whether other crates can use a crate, which they can't if it is the program.
    fn can_be_used(&self, own: &Crate) -> bool {
        own.name != self.manifest.program || own.library
    }

    fn run(
        &self,
        own: &Known,
        step: &'static str,
        words: Vec<Word>,
        bytes: u64,
    ) -> Result<Made, Failure> {
        self.runner.run(&Step {
            name: step,
            crate_name: &own.own.name,
            folder: self.sources,
            // The theorem of a program is another one if a verdict follows. No crate has a name with a dot.
            output: self
                .folder
                .join(if self.is_for_verdict || self.can_be_used(own.own) {
                    format!("{}.{step}", own.own.name)
                } else {
                    format!("{}.crate.{step}", own.own.name)
                }),
            beside: match step {
                "contracts" => BESIDE_CONTRACTS,
                "verdict" if !self.manifest.axioms.is_empty() => &[axioms::BESIDE],
                _ => &[],
            },
            copy_of: None,
            words,
            inputs: matches!(step, "contracts" | THEOREM).then_some(&own.inputs),
            threads: threads_for(step, own.inputs.lines, self.jobs),
            bytes,
        })
    }
}

/// Refuses what no proof here can have, and what the official build refuses.
pub fn check(manifest: &Manifest, crates: &[Crate]) -> Result<(), String> {
    axioms::check(&manifest.axioms)?;
    for own in crates.iter().filter(|own| own.sliced) {
        let is_whole = |other: &&Crate| own.dependencies.contains(&other.name) && !other.sliced;
        if let Some(other) = crates.iter().find(is_whole) {
            return Err(format!(
                "crate `{}` is `sliced`, but `{}`, which it depends on, isn't",
                own.name, other.name
            ));
        }
    }
    Ok(())
}

fn bytes(of_step: [u64; 2], inputs: &Inputs) -> u64 {
    of_step[usize::from(inputs.lines > LARGE_LINES)]
}
