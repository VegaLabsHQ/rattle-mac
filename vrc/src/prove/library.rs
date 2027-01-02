//! The proofs of the standard library. They are made once for each compiler, and whoever proves something over them works on a copy.
//!
//! A folder of them needs nothing else: it has the logic's sources, the logic as the proof checker has checked it, and what each
//! step made for each crate. `library.json` in it says what that is, with the hash of each file.
//!
//! The proof checker trusts what it finds in its folders. So those in the store are read-only, and no step works there.

use crate::prove::inputs::Inputs;
use crate::prove::official::{LOGIC, LogicLibrary, Official, PROGRAM_LOGIC, Setting, root_of};
use crate::prove::steps::{
    Cost, Made, Runner, Step, THEOREM, TOOK, Word, copy_tree, files_in, option, proof_files,
    read_record, remove, set_modes, texts,
};
use std::fs::{self, File, FileTimes, Permissions};
use std::io;
use std::num::NonZeroUsize;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use translate::sha256;
use vrc::compile::Failure;
use vrc::files::{cannot, hash, if_there};
use vrc::json::{Value, parse};
use vrc::lock::OutputLock;
use vrc::manifest::STANDARD_LIBRARY;
use vrc::schedule::map;
use vrc::store::Run;
use vrc::toolchain::Toolchain;

/// The version of the format of `library.json` and of what is beside it, and of how the library is proved.
const FORMAT: f64 = 2.0;

/// The file that says what a folder of proofs has. It is written last.
const ABOUT: &str = "library.json";

/// The folder of the store that has a folder of proofs for each compiler, by the hash of its file.
const KIND: &str = "proofs";

/// The folder with the sources of the logic's libraries.
const LOGIC_SOURCES: &str = "sources";

/// What the step `contracts` writes beside its output.
pub const BESIDE_CONTRACTS: &[&str] = &["below", "layouts", "records"];

/// The most threads that a step has.
pub const MOST_THREADS: usize = 6;

/// A theorem of a crate with more lines than this needs more memory with each thread, so it gets fewer.
pub const LARGE_LINES: usize = 3000;
pub const LARGE_THREADS: usize = 4;

/// A crate of the library that is proved.
pub struct Proved {
    pub name: &'static str,
    /// All crates that it depends on, even indirectly
    below: Vec<&'static str>,
    pub contracts: Made,
    /// What a verdict reads of it
    pub theorem: Made,
}

/// The proofs of the library in a folder.
pub struct Library {
    folder: PathBuf,
    pub crates: Vec<Proved>,
    /// The options for each step that proves something about a crate
    logic: Logic,
    /// The options for the verdict of a program
    program_logic: Logic,
    /// What each step took when it ran, as far as that is known
    costs: Vec<(String, Cost)>,
}

/// A logic that was checked: its list, its libraries, and what the checker made of them.
struct Logic {
    list: PathBuf,
    list_hash: String,
    libraries: Vec<(String, PathBuf)>,
    checked: Option<Made>,
}

/// What proving the library needs.
pub struct Request<'a> {
    pub toolchain: &'a Toolchain,
    pub runner: &'a Runner<'a>,
    pub home: &'a str,
    pub run: &'a Run,
    pub jobs: NonZeroUsize,
    /// Whether to make the proofs anew, even if they are there
    pub again: bool,
}

/// How many threads a step gets that proves something about a crate.
pub fn threads_for(step: &str, lines: usize, jobs: NonZeroUsize) -> usize {
    let most = if step == THEOREM && lines > LARGE_LINES {
        LARGE_THREADS
    } else {
        MOST_THREADS
    };
    jobs.get().min(most)
}

impl Library {
    /// The proofs of the store for a compiler, which are made if they aren't there. Says whether they were made now.
    pub fn prove(request: &Request) -> Result<(Self, bool), Failure> {
        let compiler = &request.toolchain.compiler.hash;
        let kind = request.run.store().join(KIND);
        fs::create_dir_all(&kind).map_err(|error| cannot("make", &kind, error))?;
        let place = kind.join(compiler);
        let _lock = OutputLock::take(&place, |owner| {
            eprintln!("vrc: waiting for another proof of the library: {owner}");
        })?;
        let failed = |error| cannot("use", &place, error);
        if !request.again
            && let Some(library) = Library::open(&place, compiler)?
        {
            return Ok((library, false));
        }
        // The name has a dot, so `vrc clean` doesn't take it for a whole one. What a run has left that was ended is used.
        let partial = kind.join(format!("{compiler}.partial"));
        if request.again {
            remove(&partial).map_err(failed)?;
        }
        fs::create_dir_all(&partial).map_err(failed)?;
        // It may have been ended just when it had made this read-only.
        set_modes(&partial, 0o755, Some(0o644)).map_err(failed)?;
        request.make(&partial)?;
        set_modes(&partial, 0o555, Some(0o444)).map_err(failed)?;
        if place.exists() {
            // The run removes its own folder when it ends, whatever is in there. Someone may still copy the old proofs, and then
            // finds that a file is missing.
            let old = request.run.make_folder("old").map_err(failed)?.join(KIND);
            // Only a folder that can be written is moved to another one.
            fs::set_permissions(&place, Permissions::from_mode(0o755)).map_err(failed)?;
            fs::rename(&place, old).map_err(failed)?;
        }
        fs::rename(&partial, &place).map_err(failed)?;
        let library = Library::open(&place, compiler)?;
        Ok((
            library.ok_or("the proofs that were made can't be read".to_string())?,
            true,
        ))
    }

    /// The copy of the proofs in a folder of its own, for whoever proves something over them. Makes it if there is none. The caller
    /// has a run of the store, so that nobody cleans the proofs away meanwhile.
    pub fn copied(
        toolchain: &Toolchain,
        store: &Path,
        to: &Path,
        jobs: NonZeroUsize,
    ) -> Result<Self, String> {
        let compiler = &toolchain.compiler;
        let failed = |error| cannot("use", to, error);
        // It takes seconds to hash all files, so that is done once. Then this tells whether something has written to one.
        let note = to.with_extension("checked");
        let stamp = if_there(stamp_of(to)).map_err(failed)?;
        let checked = if_there(fs::read_to_string(&note)).map_err(failed)?;
        if stamp.is_some()
            && stamp == checked
            && let Some(library) = Library::open(to, &compiler.hash)?
        {
            return Ok(library);
        }
        // A release has the proofs beside its compiler, in place of the store.
        let release = compiler
            .path
            .parent()
            .and_then(Path::parent)
            .map(|folder| folder.join(KIND));
        let places = [release, Some(store.join(KIND).join(&compiler.hash))];
        let is_whole = |place: &PathBuf| place.join(ABOUT).exists();
        let from = places.into_iter().flatten().find(is_whole).ok_or(
            "the standard library isn't proved yet with this compiler. That takes some minutes and 10 GB of memory. Run: \
             vrc prove --library",
        )?;
        // `vrc clean` leaves what was used last, and all that was used since the first of the runs started that still run.
        let used = FileTimes::new().set_modified(SystemTime::now());
        let noted = File::open(&from).and_then(|folder| folder.set_times(used));
        noted.map_err(|error| cannot("use", &from, error))?;
        let partial = to.with_extension("partial");
        remove(&partial).map_err(failed)?;
        remove(to).map_err(failed)?;
        copy_tree(&from, &partial)?;
        check_files(&partial, jobs).map_err(|problem| {
            format!(
                "{} is damaged: {problem}. To make it anew, run: vrc prove --library --again",
                from.display()
            )
        })?;
        fs::rename(&partial, to).map_err(failed)?;
        let stamp = stamp_of(to).map_err(failed)?;
        fs::write(&note, stamp).map_err(failed)?;
        let library = Library::open(to, &compiler.hash)?;
        library.ok_or_else(|| format!("{} is for another compiler", from.display()))
    }

    /// Opens a folder of proofs, unless there is none, or one that another compiler or another version of this program made.
    fn open(folder: &Path, compiler: &str) -> Result<Option<Self>, String> {
        let path = folder.join(ABOUT);
        let text =
            if_there(fs::read_to_string(&path)).map_err(|error| cannot("read", &path, error))?;
        let Some(text) = text else {
            return Ok(None);
        };
        let wrong = || {
            cannot(
                "use",
                &path,
                "it isn't as this program writes it. To make it anew, run: vrc prove --library --again",
            )
        };
        let about = parse(&text).map_err(|_| wrong())?;
        let is_own = about.get("format") == Some(&Value::Number(FORMAT))
            && about.get("compiler") == Some(&Value::Text(compiler.to_string()));
        if !is_own {
            return Ok(None);
        }
        let logic = |name: &str| {
            let libraries = names(about.get(name)?)?;
            Some(Logic::of(folder, name, libraries))
        };
        let (logic, program_logic) = (
            logic(LOGIC).ok_or_else(wrong)??,
            logic(PROGRAM_LOGIC).ok_or_else(wrong)??,
        );
        let made = |name: &str, step: &str| {
            let output = folder.join(format!("{name}.{step}"));
            read_record(&output)?
                .map(|(_, made)| made)
                .ok_or_else(wrong)
        };
        let (mut crates, mut costs) = (Vec::new(), Vec::new());
        for name in [LOGIC, PROGRAM_LOGIC] {
            let (_, made) = read_record(&folder.join(name))?.ok_or_else(wrong)?;
            costs.extend(made.cost.map(|cost| (name.to_string(), cost)));
        }
        for name in STANDARD_LIBRARY {
            let own = about
                .get("crates")
                .and_then(|all| all.get(name))
                .ok_or_else(wrong)?;
            let below = own.get("below").and_then(names).ok_or_else(wrong)?;
            let Some(Value::Text(read)) = own.get("verdictReads") else {
                return Err(wrong());
            };
            for step in ["contracts", THEOREM, "typing"] {
                let cost = made(name, step)?.cost;
                costs.extend(cost.map(|cost| (format!("{name} {step}"), cost)));
            }
            crates.push(Proved {
                name,
                below: STANDARD_LIBRARY
                    .into_iter()
                    .filter(|it| below.iter().any(|other| other == it))
                    .collect(),
                contracts: made(name, "contracts")?,
                theorem: made(name, read)?,
            });
        }
        Ok(Some(Library {
            folder: folder.to_path_buf(),
            crates,
            logic,
            program_logic,
            costs,
        }))
    }

    /// Where the proofs are.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// What each step took, and all of them one after the other.
    pub fn costs(&self) -> (&[(String, Cost)], Cost) {
        (
            &self.costs,
            Cost::sum(self.costs.iter().map(|(_, cost)| *cost)),
        )
    }

    /// The crates that these ones are and depend on, each after those that it depends on.
    pub fn needed<'a>(&'a self, names: &'a [String]) -> impl Iterator<Item = &'a Proved> {
        let is_needed = |name: &str| {
            let mut used = self
                .crates
                .iter()
                .filter(|it| names.iter().any(|own| own == it.name));
            used.any(|it| it.name == name || it.below.contains(&name))
        };
        self.crates.iter().filter(move |it| is_needed(it.name))
    }

    /// The options that name the logic for a step that proves something about a crate, or for the verdict of a program.
    pub fn logic_words(&self, is_verdict: bool) -> Vec<Word> {
        let logic = if is_verdict {
            &self.program_logic
        } else {
            &self.logic
        };
        logic.words()
    }
}

impl Logic {
    /// The logic with this name in a folder of proofs, with its libraries in order.
    fn of(folder: &Path, name: &str, libraries: Vec<String>) -> Result<Self, String> {
        let list = folder.join(format!("{name}.hashes"));
        let list_hash = hash(&list).map_err(|error| cannot("read", &list, error))?;
        let sources = folder.join(LOGIC_SOURCES);
        let place = |name: String| (name.clone(), sources.join(name));
        Ok(Logic {
            list,
            list_hash,
            libraries: libraries.into_iter().map(place).collect(),
            checked: read_record(&folder.join(name))?.map(|(_, made)| made),
        })
    }

    fn words(&self) -> Vec<Word> {
        let mut words: Vec<Word> = option("--logic-hashes", &self.list, &self.list_hash).into();
        for (name, folder) in &self.libraries {
            words.extend(texts(["--logic"]));
            // The list has the hash of each.
            let (start, hash) = (format!("{name}="), String::new());
            words.push(Word::Read {
                start,
                path: folder.clone(),
                hash,
            });
        }
        if let Some(checked) = &self.checked {
            words.extend(option("--checked-logic", &checked.path, &checked.hash));
        }
        words
    }
}

impl Request<'_> {
    /// Proves the library in a folder. Steps whose output is there from the same inputs aren't run again.
    fn make(&self, folder: &Path) -> Result<(), Failure> {
        let failed = |error| cannot("write", folder, error);
        let official = Official::find(self.home)?;
        let settings = official.settings()?;
        let sources = folder.join(LOGIC_SOURCES);
        remove(&sources).map_err(failed)?;
        fs::create_dir(&sources).map_err(failed)?;
        for library in official.logic(PROGRAM_LOGIC)? {
            copy_modules(&library, &sources.join(&library.name))
                .map_err(|error| cannot("copy", &library.folder, error))?;
        }

        let (mut about, mut base) = (Vec::new(), None);
        let mut logic = None;
        for name in [LOGIC, PROGRAM_LOGIC] {
            let libraries = official.logic(name)?;
            let own = self.check_logic(folder, name, &libraries, base.as_ref())?;
            let names = libraries
                .into_iter()
                .map(|library| Value::Text(library.name));
            about.push((name, Value::List(names.collect())));
            base = own.checked.clone();
            // The crates are proved in the first one.
            logic.get_or_insert(own);
        }
        let logic = logic.expect("there are two");

        let mut done: Vec<Proved> = Vec::new();
        for setting in &settings {
            let proved = self.prove_crate(folder, &official, setting, &logic, &done)?;
            done.push(proved);
        }
        let crates = done.iter().map(|own| {
            let names = own.below.iter().map(|name| Value::Text(name.to_string()));
            let end = own
                .theorem
                .path
                .extension()
                .unwrap_or_default()
                .to_string_lossy();
            let fields = [
                ("below", Value::List(names.collect())),
                ("verdictReads", Value::Text(end.into_owned())),
            ];
            let fields = fields.map(|(name, value)| (name.to_string(), value));
            (own.name.to_string(), Value::Object(fields.into()))
        });
        about.push(("crates", Value::Object(crates.collect())));
        self.describe(folder, about).map_err(failed)?;
        Ok(())
    }

    /// Has the proof checker check a logic, over one that has a part of its libraries.
    fn check_logic(
        &self,
        folder: &Path,
        name: &'static str,
        libraries: &[LogicLibrary],
        base: Option<&Made>,
    ) -> Result<Logic, Failure> {
        let mut list = String::new();
        for library in libraries {
            list +=
                &library_line(library).map_err(|error| cannot("read", &library.folder, error))?;
        }
        let path = folder.join(format!("{name}.hashes"));
        fs::write(&path, list).map_err(|error| cannot("write", &path, error))?;
        let names = libraries.iter().map(|library| library.name.clone());
        let mut logic = Logic::of(folder, name, names.collect())?;
        logic.checked = None;
        let made = self.runner.run(&Step {
            name: "logic",
            crate_name: name,
            folder,
            output: folder.join(name),
            beside: &[],
            copy_of: base.map(|base| base.path.as_path()),
            words: logic.words(),
            inputs: None,
            threads: self.jobs.get().min(MOST_THREADS),
            bytes: 1_000_000_000,
        })?;
        logic.checked = Some(made);
        Ok(logic)
    }

    /// Runs the steps of a crate, over those that are proved.
    fn prove_crate(
        &self,
        folder: &Path,
        official: &Official,
        setting: &Setting,
        logic: &Logic,
        done: &[Proved],
    ) -> Result<Proved, Failure> {
        let name = setting.name;
        let used = done
            .iter()
            .filter(|other| setting.dependencies.contains(&other.name));
        let mut below: Vec<&'static str> = used
            .flat_map(|other| [&other.below[..], &[other.name]].concat())
            .collect();
        below.sort_unstable();
        below.dedup();
        let below: Vec<&Proved> = done
            .iter()
            .filter(|other| below.contains(&other.name))
            .collect();
        let below_names: Vec<&'static str> = below.iter().map(|other| other.name).collect();

        let root = root_of(name);
        let inputs = Inputs::read(&official.sources, &root, &[])?;
        let contracts_below = || {
            below.iter().flat_map(|other| {
                option("--contracts", &other.contracts.path, &other.contracts.hash)
            })
        };
        let of_sources = || {
            let mut words = Vec::new();
            if let Some(depth) = setting.type_depth {
                words.extend(texts(["--max-type-depth".to_string(), depth.to_string()]));
            }
            for used in &setting.dependencies {
                let own = &self.toolchain.library[used];
                words.extend(option(
                    "--interface",
                    &own.interface.path,
                    &own.interface.hash,
                ));
                if setting.needs_layouts {
                    words.extend(option(
                        "--codegen-interface",
                        &own.layouts.path,
                        &own.layouts.hash,
                    ));
                }
            }
            words.extend(contracts_below());
            words
        };
        let sliced = || texts(setting.is_sliced.then_some("--sliced"));
        let step = |step: &'static str, library: String, words: Vec<Word>, bytes: u64| Step {
            name: step,
            crate_name: name,
            folder: &official.sources,
            output: folder.join(format!("{name}.{step}")),
            beside: if step == "contracts" {
                BESIDE_CONTRACTS
            } else {
                &[]
            },
            copy_of: None,
            words: texts(["--library-crates".to_string(), library])
                .chain(logic.words())
                .chain(words)
                .collect(),
            inputs: (step != "typing").then_some(&inputs),
            threads: threads_for(step, inputs.lines, self.jobs),
            bytes,
        };
        // As measured on this library, with some room. `vrc/PROVE.md` has the numbers.
        let [for_contracts, for_theorem, for_typing] = if setting.is_large {
            [5_000_000_000, 10_000_000_000, 2_500_000_000]
        } else {
            [1_900_000_000, 2_500_000_000, 800_000_000]
        };

        let mut words = of_sources();
        words.extend(proof_files("--antt", &inputs.specs));
        words.extend(texts(["--untracked", &root]));
        let library = [&below_names[..], &[name]].concat().join(",");
        let contracts = self
            .runner
            .run(&step("contracts", library, words, for_contracts))?;

        let mut words = of_sources();
        words.extend(option("--contracts", &contracts.path, &contracts.hash));
        for module in &setting.unproved {
            words.extend(texts(["--unproved-module", module]));
        }
        words.extend(proof_files("--antt", &inputs.proofs));
        words.extend(sliced());
        words.extend(texts(["--untracked", &root]));
        let theorem = self
            .runner
            .run(&step(THEOREM, name.to_string(), words, for_theorem))?;

        let mut words: Vec<Word> = contracts_below().collect();
        words.push(theorem.word());
        words.extend(sliced());
        let typing = self
            .runner
            .run(&step("typing", name.to_string(), words, for_typing))?;
        Ok(Proved {
            name,
            below: below_names,
            contracts,
            // A verdict checks the types of what it takes of a sliced crate. The theorem of any other has them checked.
            theorem: if setting.is_sliced { theorem } else { typing },
        })
    }

    /// Writes what a folder has. After this it is whole.
    fn describe(&self, folder: &Path, about: Vec<(&str, Value)>) -> io::Result<()> {
        let text = |text: &str| Value::Text(text.to_string());
        let hashes = hashes_in(folder, self.jobs)?;
        let files = hashes
            .into_iter()
            .map(|(path, hash)| (path, Value::Text(hash)));
        let mut fields = vec![
            ("format", Value::Number(FORMAT)),
            ("compiler", text(&self.toolchain.compiler.hash)),
        ];
        fields.extend(about);
        fields.push(("files", Value::Object(files.collect())));
        let fields = fields
            .into_iter()
            .map(|(name, value)| (name.to_string(), value));
        fs::write(
            folder.join(ABOUT),
            format!("{}\n", Value::Object(fields.collect())),
        )
    }
}

impl Made {
    /// The word that gives the output to a step.
    pub fn word(&self) -> Word {
        Word::Read {
            start: String::new(),
            path: self.path.clone(),
            hash: self.hash.clone(),
        }
    }
}

/// The modules of a library, by their paths in its folder. Some are links to those of others.
fn modules_of(library: &LogicLibrary) -> io::Result<Vec<String>> {
    let mut files = files_in(&library.folder)?;
    files.retain(|file| file.ends_with(".antt"));
    Ok(files)
}

fn copy_modules(library: &LogicLibrary, to: &Path) -> io::Result<()> {
    for file in modules_of(library)? {
        let to = to.join(&file);
        fs::create_dir_all(to.parent().expect("it is in the folder"))?;
        fs::copy(library.folder.join(file), to)?;
    }
    Ok(())
}

/// The line of a library in the list that each step compares its files with, as the official `bazel/hash_library.sh` writes it.
fn library_line(library: &LogicLibrary) -> io::Result<String> {
    let files = modules_of(library)?;
    let mut contents = Vec::new();
    for file in &files {
        contents.extend(fs::read(library.folder.join(file))?);
        contents.push(0);
    }
    let hashed = [&(contents.len() as u64).to_le_bytes()[..], &contents].concat();
    let hash = sha256::hex(&hashed);
    Ok(format!("{} {hash} {}\n", library.name, files.join(" ")))
}

/// The hash of each file in a folder of proofs, but for the one that has these hashes and those that only say what a step took.
fn hashes_in(folder: &Path, jobs: NonZeroUsize) -> io::Result<Vec<(String, String)>> {
    let mut files = files_in(folder)?;
    files.retain(|file| file != ABOUT && Path::new(file).extension().is_none_or(|it| it != TOOK));
    let hashed = map(&files, jobs, |file| {
        Ok((file.clone(), hash(&folder.join(file))?))
    });
    hashed.into_iter().collect()
}

/// Compares the files of a folder of proofs with the hashes that it says they have.
fn check_files(folder: &Path, jobs: NonZeroUsize) -> Result<(), String> {
    let found = hashes_in(folder, jobs).map_err(|error| error.to_string())?;
    let text = fs::read_to_string(folder.join(ABOUT)).map_err(|error| error.to_string())?;
    let about = parse(&text).map_err(|error| error.to_string())?;
    let Some(Value::Object(listed)) = about.get("files") else {
        return Err(format!("{ABOUT} lists no files"));
    };
    let mut listed = listed.iter();
    for (path, hash) in &found {
        match listed.next() {
            Some((own, Value::Text(known))) if own == path && known == hash => {}
            Some((own, _)) if own != path => {
                return Err(format!("it has {path}, where {own} should be"));
            }
            _ => return Err(format!("{path} isn't what it was")),
        }
    }
    listed
        .next()
        .map_or(Ok(()), |(path, _)| Err(format!("{path} is missing")))
}

/// What the system says of each file in a folder. It changes whenever something writes to one of them, or puts another in its place.
fn stamp_of(folder: &Path) -> io::Result<String> {
    let mut lines = String::new();
    for path in files_in(folder)? {
        let it = fs::metadata(folder.join(&path))?;
        let times = (it.mtime(), it.mtime_nsec(), it.ctime(), it.ctime_nsec());
        lines += &format!("{path} {} {} {times:?}\n", it.ino(), it.size());
    }
    Ok(sha256::hex(lines.as_bytes()))
}

fn names(value: &Value) -> Option<Vec<String>> {
    let Value::List(values) = value else {
        return None;
    };
    let name = |value: &Value| match value {
        Value::Text(name) => Some(name.clone()),
        _ => None,
    };
    values.iter().map(name).collect()
}
