//! `vrc prove` with a compiler that is a shell script, in a home folder with a small copy of what the official build says: which
//! steps it runs, with which words, what it runs again after an edit, and how it shares the computer.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use support::bodies::{Crate, Crossing, checked_program, hints, runs};
use support::build::Builder;
use support::encode::{constant, ty};
use support::{Fake, Unsealed, build_command, crate_value, errors_of, json_of, until, write};
use translate::sha256;
use vrc::json::Value;
use vrc::manifest::STANDARD_LIBRARY;
use vrc::pins::{apple_tools, official_sources, reference_pack};

/// A crate of the library in the official build files: its name, its other fields, and how many lines it has.
const LIBRARY: [(&str, &str, usize); 7] = [
    (
        "core",
        "large = True, needs_type_depth = 2, sliced = True, unproved = [\"any-unproved\", \"mem-unproved\"], uses_core = False,",
        3001,
    ),
    ("os", "needs_type_depth = 1, sliced = True,", 3000),
    (
        "access",
        "needs_type_depth = 0, sliced = True, deps = [\"//library/os\"],",
        1,
    ),
    (
        "heap",
        "const_eval = True, sliced = True, deps = [\"//library/access\", \"//library/os\"],",
        1,
    ),
    ("global", "sliced = True,", 1),
    ("alloc", "sliced = True, deps = [\"//library/global\"],", 1),
    (
        "std",
        "large = True, sliced = True, deps = [\"//library/alloc\", \"//library/heap\"],",
        1,
    ),
];

/// The libraries of the logic, in their order. The last is only for programs.
const LOGIC: [&str; 5] = [
    "std",
    "RattleTypes",
    "RattleCallTable",
    "RattleChecker",
    "RattleLinuxHost",
];

/// What `vm_stat` says when there is enough memory.
const ENOUGH: &str = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
Pages free:                             1000000.\n\
Pages inactive:                         1000000.\n\
Pages speculative:                            0.\n\
Pages purgeable:                              0.\n";

/// A home folder, and a toolchain with a program.
struct Home {
    fake: Fake,
    folder: PathBuf,
}

impl Home {
    /// Makes one with a program of these crates, which are those of [`Fake::new`].
    fn new(name: &str, crates: &[(&str, &[&str])]) -> Self {
        let fake = Fake::new(&format!("prove-{name}"), crates);
        let folder = fake.folder.join("home");
        let home = folder.to_str().unwrap();
        let official = official_sources(home).join("rattle");
        let logic = r#"
logic(name = "first", libraries = {"//antt:std": "std"})
logic(name = "stated", base = ":first", libraries = {"//logic/types": "RattleTypes", "//logic/linux/table": "RattleCallTable"})
logic(name = "logic", base = ":stated", libraries = {"//logic/checker": "RattleChecker"})
logic(name = "linux_logic", base = ":logic", libraries = {"//logic/linux/host": "RattleLinuxHost"})
"#;
        write(&official.join("bazel/BUILD.bazel"), logic);
        write(
            &official.join("antt/BUILD.bazel"),
            "antt_own_library(name = \"std\", folder = \"lib\")",
        );
        for (folder, text) in [
            ("antt/lib", "a"),
            ("logic/types", "b"),
            ("logic/checker", "d"),
            ("logic/linux/host", "e"),
        ] {
            write(&official.join(folder).join("src/Lib.antt"), text);
        }
        write(&official.join("logic/types/src/Lib/More.antt"), "more");
        write(&official.join("logic/types/src/notes.md"), "no module");
        write(&reference_pack(home).join("call-table/src/Lib.antt"), "c");
        for (name, fields, lines) in LIBRARY {
            let own = official.join("library").join(name);
            write(
                &own.join("BUILD.bazel"),
                format!("rattle_library(name = \"{name}\", {fields})"),
            );
            write(
                &own.join("src/lib.rt"),
                format!("pub {name}\n{}", "\n".repeat(lines - 1)),
            );
        }
        let core = official.join("library/core");
        for file in [
            "specs/Lib.antt",
            "specs/Deep/Lib.antt",
            "lemmas/Auto.antt",
            "proofs/Lib.antt",
            "proofs/Impls/A.antt",
            "proofs/Impls.antt",
        ] {
            write(&core.join(file), file);
        }
        // Our copy of Apple's tools is the real one.
        let real = std::env::var("HOME").unwrap();
        fs::create_dir_all(folder.join(".vega")).unwrap();
        let toolchains = ".vega/toolchains";
        symlink(Path::new(&real).join(toolchains), folder.join(toolchains)).unwrap();

        // The start of a program, in place of the runtime.
        let object = fake.folder.join("toolchain/runtime/start.o");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/start.c");
        let tools = apple_tools(&real).unwrap();
        let mut clang = Command::new(tools.clang);
        clang
            .arg("-isysroot")
            .arg(tools.sdk)
            .arg("-mmacosx-version-min=14.4");
        build_command(clang.arg("-c").arg(source).arg("-o").arg(object));

        for (name, _) in crates {
            // Not each test has MIR to say something of, but `vrc` reads all.
            let file = Crate::new(name).file();
            write(&fake.sources(name).join(format!("{name}.bodies")), file);
        }
        let own = Home { fake, folder };
        own.give(5, 5);
        own.program(
            "bin/vm_stat",
            &format!("cat {}", own.folder.join("memory").display()),
        );
        write(&own.folder.join("memory"), ENOUGH);
        // What heavy programs are started with logs who has the lock, and what the environment says.
        let log = own.fake.folder.join("toolchain/log");
        let script = format!(
            "[ \"$1\" = --wait ] || exit 1\nshift\n[ \"$1\" != /usr/bin/true ] || exit 0\n\
             echo \"hold for $(readlink {lock} | cut -d'|' -f3), told ${{FOR_WRAPPER:-nothing}}\" >> {log}\n\"$@\"\nstatus=$?\n\
             echo 'let go' >> {log}\nexit $status",
            lock = own.lock().display(),
            log = log.display()
        );
        own.program("bin/wrapper", &script);
        own.wrap(&format!(
            "[\"{}\", \"--wait\"]",
            own.folder.join("bin/wrapper").display()
        ));
        own
    }

    /// Makes one whose library is proved.
    fn with_library(name: &str, crates: &[(&str, &[&str])]) -> Self {
        let home = Home::new(name, crates);
        home.succeed(&["--library"]);
        home.fake.forget();
        home
    }

    /// Says what heavy programs are started with.
    fn wrap(&self, words: &str) {
        write(&self.folder.join(".vega/heavy-wrapper.json"), words);
    }

    fn program(&self, path: &str, script: &str) {
        let path = self.folder.join(path);
        write(&path, format!("#!/bin/sh\n{script}\n"));
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The folder of the official sources that the paths in their build files are from.
    fn official(&self) -> PathBuf {
        official_sources(self.folder.to_str().unwrap()).join("rattle")
    }

    fn lock(&self) -> PathBuf {
        self.folder.join(".cache/vega/heavy.lock")
    }

    /// The command `vrc prove` with these words, for the store and, unless it is about the library, the program.
    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(self.fake.folder.join("toolchain/bin/vrc"));
        command
            .arg("prove")
            .args(words)
            .arg("--store")
            .arg(self.fake.store());
        if !words.contains(&"--library") {
            command.arg("--manifest").arg(self.fake.manifest());
        }
        let path = format!(
            "{}:{}",
            self.folder.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        command
            .env("HOME", &self.folder)
            .env("PATH", path)
            .env_remove("FOR_WRAPPER");
        command
    }

    fn prove(&self, words: &[&str]) -> Output {
        self.command(words).output().unwrap()
    }

    fn succeed(&self, words: &[&str]) -> Output {
        let output = self.prove(words);
        assert!(
            output.status.success(),
            "{}{}",
            said(&output),
            errors_of(&output)
        );
        output
    }

    /// What a command says that has to fail with this exit code.
    fn refused(&self, code: i32, words: &[&str]) -> String {
        let output = self.prove(words);
        let said = errors_of(&output);
        assert_eq!(output.status.code(), Some(code), "{said}");
        said
    }

    /// Starts to prove something, and waits until it says this.
    fn start_until(&self, words: &[&str], said: &str) -> Child {
        let errors = fs::File::create(self.folder.join("errors")).unwrap();
        let mut command = self.command(words);
        let child = command
            .stdout(Stdio::null())
            .stderr(errors)
            .spawn()
            .unwrap();
        self.says(said);
        child
    }

    /// Waits until that one says this too.
    fn says(&self, said: &str) {
        let errors = self.folder.join("errors");
        until(said, || fs::read_to_string(&errors).unwrap().contains(said));
    }

    /// Waits for that one, which has to succeed, and gives all that it said.
    fn ended(&self, mut child: Child) -> String {
        let status = child.wait().unwrap();
        let said = fs::read_to_string(self.folder.join("errors")).unwrap();
        assert!(status.success(), "{said}");
        said
    }

    /// The proving steps that ran since the log was emptied, in their order.
    fn steps(&self) -> Vec<String> {
        let log = self.fake.log();
        let started = log.iter().filter_map(|line| line.strip_prefix("start "));
        let is_front_end =
            |step: &&str| step.starts_with("interface ") || step.starts_with("bodies ");
        started
            .filter(|step| !is_front_end(step))
            .map(str::to_string)
            .collect()
    }

    /// The command line of a step, with short names for the folders that differ in each test.
    fn words(&self, step: &str, name: &str) -> String {
        let mut words = self.fake.words(step, name);
        let store = self.fake.store().join("proofs").display().to_string();
        let library = self
            .fake
            .folder
            .join("toolchain/library")
            .display()
            .to_string();
        let own = self.proofs().display().to_string();
        for (path, short) in [
            (&format!("{own}/library"), "COPY"),
            (&own, "OWN"),
            (&store, "STORE"),
            (&library, "LIB"),
        ] {
            words = words.replace(path, short);
        }
        let compiler =
            sha256::hex(&fs::read(self.fake.folder.join("toolchain/bin/rattle")).unwrap());
        words.replace(&format!("STORE/{compiler}.partial"), "NEW")
    }

    fn proofs(&self) -> PathBuf {
        self.fake.folder.join("program/build/proofs")
    }

    /// The folder in the store with the proofs of the library.
    fn stored(&self) -> PathBuf {
        let compiler = fs::read(self.fake.folder.join("toolchain/bin/rattle")).unwrap();
        self.fake
            .store()
            .join("proofs")
            .join(sha256::hex(&compiler))
    }

    /// Has the compiler give a verdict for a program that ends with the first number, while the build makes one that ends with
    /// the second.
    fn give(&self, checked: u64, built: u64) {
        let file = checked_program(&[app(checked)], &runs(&hints(&[app(built)])));
        self.give_file(&file);
    }

    fn give_file(&self, file: &[u8]) {
        write(&self.proofs().join("given"), file);
        // The compiler gives it only if it runs again.
        let old = self.proofs().join("app.verdict");
        if old.exists() {
            fs::remove_file(old).unwrap();
        }
    }

    /// Changes the crate with the fields that not every crate has.
    fn set_crates(&self, program: &str, crates: &[Value], axioms: &[&str]) {
        self.fake.write_manifest(program, crates);
        let text = fs::read_to_string(self.fake.manifest()).unwrap();
        let axioms: Vec<String> = axioms.iter().map(|axiom| format!("\"{axiom}\"")).collect();
        let changed = text.replace(
            "\"axioms\":[]",
            &format!("\"axioms\":[{}]", axioms.join(",")),
        );
        assert!(axioms.is_empty() || changed != text);
        write(&self.fake.manifest(), changed);
    }
}

fn said(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// The options that name the logic in a folder.
fn logic(folder: &str, name: &str, libraries: &[&str]) -> String {
    let libraries = libraries
        .iter()
        .map(|library| format!("--logic {library}={folder}/sources/{library} "));
    format!(
        "--logic-hashes {folder}/{name}.hashes {}--checked-logic {folder}/{name}",
        libraries.collect::<String>()
    )
}

/// The library's crates in this folder that a step reads.
fn read(option: &str, folder: &str, names: &[&str], kind: &str) -> String {
    names
        .iter()
        .map(|name| format!("{option} {folder}/{name}.{kind} "))
        .collect()
}

fn text(text: &str) -> Value {
    Value::Text(text.to_string())
}

/// Two crates that others use, and a program.
const CHAIN: &[(&str, &[&str])] = &[
    ("low", &["core"]),
    ("middle", &["std", "low"]),
    ("app", &["core", "middle"]),
];

#[test]
fn prove_runs_the_steps_of_the_library_with_the_official_options() {
    let home = Home::new("library", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let output = home.succeed(&["--library", "--jobs", "15"]);
    let mut expected = vec!["logic logic".to_string(), "logic linux_logic".to_string()];
    for name in STANDARD_LIBRARY {
        expected.extend(["contracts", "theorem", "typing"].map(|step| format!("{step} {name}")));
    }
    assert_eq!(home.steps(), expected);

    let own = logic("NEW", "logic", &LOGIC[..4]);
    let without = |words: &str| words.split_once(" --checked-logic").unwrap().0.to_string();
    let first = |step: &str, name: &str, threads: u32| {
        format!("{step} --crate-name {name} --output NEW/{name}.{step} --threads {threads}")
    };
    let logics = [("logic", 4), ("linux_logic", 5)];
    for (name, count) in logics {
        let words = without(&logic("NEW", name, &LOGIC[..count]));
        assert_eq!(
            home.words("logic", name),
            format!("logic --crate-name {name} --output NEW/{name} --threads 6 {words}")
        );
    }

    // The specs, the lemmas, and those proofs that say what an impl promises.
    let specs = [
        "Deep/Lib.antt=library/core/specs/Deep/Lib.antt",
        "Lib.antt=library/core/specs/Lib.antt",
        "Lemmas/Auto.antt=library/core/lemmas/Auto.antt",
        "../proofs/Impls.antt=library/core/proofs/Impls.antt",
        "../proofs/Impls/A.antt=library/core/proofs/Impls/A.antt",
    ];
    let specs: String = specs.iter().map(|file| format!("--antt {file} ")).collect();
    let proofs = ["Impls.antt", "Impls/A.antt", "Lib.antt"];
    let proofs: String = proofs
        .iter()
        .map(|file| format!("--antt {file}=library/core/proofs/{file} "))
        .collect();
    let core = [
        format!(
            "{} --library-crates core {own} --max-type-depth 2 {specs}--untracked library/core/src/lib.rt",
            first("contracts", "core", 6)
        ),
        format!(
            "{} --library-crates core {own} --max-type-depth 2 --contracts NEW/core.contracts --unproved-module any-unproved \
             --unproved-module mem-unproved {proofs}--sliced --untracked library/core/src/lib.rt",
            first("theorem", "core", 4)
        ),
        format!(
            "{} --library-crates core {own} NEW/core.theorem --sliced",
            first("typing", "core", 6)
        ),
    ];
    for (step, words) in ["contracts", "theorem", "typing"].iter().zip(core) {
        assert_eq!(home.words(step, "core"), words);
    }

    // Only a crate whose constants need them gets the layouts. All contracts below are given, and `std` has one of them only through another.
    let interfaces: String = ["core", "os", "access"]
        .iter()
        .map(|name| {
            format!(
                "--interface LIB/{name}.interface --codegen-interface LIB/{name}.codegen-interface "
            )
        })
        .collect();
    let below = read("--contracts", "NEW", &["core", "os", "access"], "contracts");
    assert_eq!(
        home.words("contracts", "heap"),
        format!(
            "{} --library-crates core,os,access,heap {own} {interfaces}{below}--untracked library/heap/src/lib.rt",
            first("contracts", "heap", 6)
        )
    );
    let interfaces = read(
        "--interface",
        "LIB",
        &["core", "heap", "alloc"],
        "interface",
    );
    let below = read("--contracts", "NEW", &STANDARD_LIBRARY[..6], "contracts");
    assert_eq!(
        home.words("theorem", "std"),
        format!(
            "{} --library-crates std {own} {interfaces}{below}--contracts NEW/std.contracts --sliced --untracked library/std/src/lib.rt",
            first("theorem", "std", 6)
        )
    );
    assert_eq!(
        home.words("typing", "std"),
        format!(
            "{} --library-crates std {own} {below}NEW/std.theorem --sliced",
            first("typing", "std", 6)
        )
    );
    assert!(
        home.words("theorem", "os").contains("--threads 6 "),
        "3,000 lines aren't many"
    );

    let told = said(&output);
    assert!(
        told.contains("core theorem: ") && told.contains("the standard library took "),
        "{told}"
    );
    assert!(
        told.contains(
            "proved to MIR; tested below it (the judge has no result for this vrc and its compiler)"
        ),
        "{told}"
    );
}

#[test]
fn prove_lists_the_logic_as_the_official_script_does() {
    let home = Home::with_library("logic", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let line = |name: &str, contents: &[u8], files: &str| {
        let hashed = [&[contents.len() as u8, 0, 0, 0, 0, 0, 0, 0], contents].concat();
        format!("{name} {} {files}\n", sha256::hex(&hashed))
    };
    let lines = [
        line("std", b"a\0", "Lib.antt"),
        line("RattleTypes", b"b\0more\0", "Lib.antt Lib/More.antt"),
        line("RattleCallTable", b"c\0", "Lib.antt"),
        line("RattleChecker", b"d\0", "Lib.antt"),
        line("RattleLinuxHost", b"e\0", "Lib.antt"),
    ];
    let list = |name: &str| fs::read_to_string(home.stored().join(name)).unwrap();
    assert_eq!(list("logic.hashes"), lines[..4].concat());
    assert_eq!(list("linux_logic.hashes"), lines.concat());
    // The second logic is checked over a copy of the first.
    let deep = home.stored().join("linux_logic/deep");
    assert!(deep.join("logic").exists() && deep.join("linux_logic").exists());
    assert!(!home.stored().join("sources/RattleTypes/notes.md").exists());
}

#[test]
fn prove_makes_the_library_once_and_keeps_it_read_only() {
    let home = Home::with_library("once", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let stored = home.stored();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        [mode(&stored), mode(&stored.join("logic/deep"))],
        [0o555; 2]
    );
    assert_eq!(
        [
            mode(&stored.join("core.theorem")),
            mode(&stored.join("library.json"))
        ],
        [0o444; 2]
    );
    assert!(!stored.join("core.theorem.cache").exists());
    let count = fs::read_dir(home.fake.store().join("proofs"))
        .unwrap()
        .count();
    assert_eq!(count, 2, "the proofs and a file to lock");

    let again = said(&home.succeed(&["--library"]));
    assert_eq!(home.steps(), Vec::<String>::new());
    assert!(
        again.contains("the standard library was already there, and took "),
        "{again}"
    );
    assert!(again.contains("core theorem: "), "{again}");
    // What a step took is another time whenever it runs. So no file that has to be the same then has it.
    let took = fs::read_to_string(stored.join("core.theorem.took")).unwrap();
    assert!(
        took.starts_with("{\"seconds\":") && took.contains("\"bytes\":"),
        "{took}"
    );
    for file in ["core.theorem.made", "library.json"] {
        let text = fs::read_to_string(stored.join(file)).unwrap();
        assert!(!text.contains("seconds"), "{text}");
        assert!(!text.contains(".took"), "{text}");
    }
    home.succeed(&["--library", "--again"]);
    assert_eq!(home.steps().len(), 23);
    // Until there are new ones, the old proofs stay.
    let hook = home.official().join("library/std/src/theorem.sh");
    write(&hook, "exit 1");
    home.refused(1, &["--library", "--again"]);
    home.succeed(&["app"]);
    fs::remove_file(hook).unwrap();

    // Another compiler has proofs of its own.
    let compiler = home.fake.folder.join("toolchain/bin/rattle");
    let script = fs::read_to_string(&compiler).unwrap();
    write(&compiler, script + "# another\n");
    home.fake.forget();
    home.succeed(&["--library"]);
    assert_eq!(home.steps().len(), 23);
    assert!(stored.exists() && home.stored() != stored);
}

#[test]
fn prove_goes_on_where_a_step_has_failed() {
    let home = Home::new("on", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let hook =
        official_sources(home.folder.to_str().unwrap()).join("rattle/library/heap/src/theorem.sh");
    write(
        &hook,
        "echo 'error: `f` has goals' >&2; echo ' --> library/heap/src/lib.rt:4:1' >&2; exit 1",
    );
    let said = home.refused(1, &["--library"]);
    assert!(said.contains("error: `f` has goals"), "{said}");
    assert_eq!(home.steps().last().unwrap(), "theorem heap");
    assert!(!home.stored().exists());
    let partial = home.stored().with_extension("partial");
    assert!(partial.join("access.typing").exists() && !partial.join("heap.theorem").exists());

    // A file beside the sources counts as one of them, so the contracts of that crate are made again.
    fs::remove_file(&hook).unwrap();
    home.fake.forget();
    home.succeed(&["--library"]);
    let steps = home.steps();
    assert_eq!((steps[0].as_str(), steps.len()), ("contracts heap", 12));
}

#[test]
fn prove_holds_the_lock_and_the_wrapper_for_one_theorem_at_a_time() {
    let home = Home::new("wrapper", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let output = home
        .command(&["--library"])
        .env("FOR_WRAPPER", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", errors_of(&output));
    let log = home.fake.log();
    let held: Vec<&String> = log
        .iter()
        .filter(|line| line.starts_with("hold "))
        .collect();
    let expected: Vec<String> = STANDARD_LIBRARY
        .map(|name| format!("hold for vrc prove: theorem of {name}, told 1"))
        .into();
    assert_eq!(held, expected.iter().collect::<Vec<_>>());
    for (number, line) in log
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("hold "))
    {
        let name = line.split([' ', ',']).nth(6).unwrap();
        let during = [
            format!("start theorem {name}"),
            format!("end theorem {name}"),
            "let go".to_string(),
        ];
        assert_eq!(log[number + 1..number + 4], during);
    }
    assert!(
        !home.lock().is_symlink(),
        "nobody holds the lock when it ends"
    );
}

#[test]
fn prove_works_without_a_wrapper_but_not_with_one_that_fails() {
    let home = Home::new("no-wrapper", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    home.wrap("[\"/usr/bin/false\"]");
    let said = home.refused(1, &["--library"]);
    assert!(
        said.contains("what heavy programs are started with can't start one: /usr/bin/false"),
        "{said}"
    );
    for wrong in ["{}", "[]", "[\"wrapper\"]", "[1]", "["] {
        home.wrap(wrong);
        let said = home.refused(1, &["--library"]);
        assert!(
            said.contains(
                "must be a list of words that starts with the absolute path of a program"
            ),
            "{wrong}: {said}"
        );
    }
    fs::remove_file(home.folder.join(".vega/heavy-wrapper.json")).unwrap();
    home.succeed(&["--library"]);
}

#[test]
fn prove_waits_for_the_lock_of_a_process_that_runs() {
    let home = Home::new("waits", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    // This process is one that has started `vrc`, so that would wait for itself.
    let start = |process: u32| {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "LC_ALL=C TZ=UTC ps -o lstart= -p $0 | sed 's/ *$//'",
            &process.to_string(),
        ]);
        let text = String::from_utf8(command.output().unwrap().stdout).unwrap();
        let mut command = Command::new("/bin/date");
        command.env("TZ", "UTC").env("LC_ALL", "C").args([
            "-j",
            "-f",
            "%a %b %d %T %Y",
            text.trim(),
            "+%s",
        ]);
        String::from_utf8(command.output().unwrap().stdout)
            .unwrap()
            .trim()
            .to_string()
    };
    let own = std::process::id();
    symlink(format!("{own}|{}|a test", start(own)), home.lock()).unwrap();
    let said = home.refused(1, &["--library"]);
    assert!(
        said.contains("so this would wait forever") && said.contains("|a test"),
        "{said}"
    );
    fs::remove_file(home.lock()).unwrap();

    // It ends soon by itself if this test fails.
    let mut other = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    symlink(
        format!("{}|{}|other work", other.id(), start(other.id())),
        home.lock(),
    )
    .unwrap();
    let waiting = home.start_until(&["--library"], "|other work");
    assert!(!home.steps().contains(&"theorem core".to_string()));
    // The lock of a process that is gone goes to the next one.
    other.kill().unwrap();
    other.wait().unwrap();
    let said = home.ended(waiting);
    assert!(said.contains("is gone, so this takes it over"), "{said}");
}

#[test]
fn prove_waits_for_memory_and_names_what_has_it() {
    let home = Home::new("memory", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    // This is enough for the contracts of `core`, but not for its theorem.
    write(
        &home.folder.join("memory"),
        ENOUGH.replace("1000000", "200000"),
    );
    let waiting = home.start_until(
        &["--library"],
        "vrc: waiting for 10.0 GB of memory. These have the most:\n  ",
    );
    let before = home.steps();
    assert_eq!(before.last().unwrap(), "contracts core");
    write(&home.folder.join("memory"), ENOUGH);
    home.ended(waiting);
    assert!(home.steps().len() > before.len());
}

#[test]
fn prove_tells_a_step_that_was_ended_from_one_that_refuses() {
    let home = Home::with_library("ended", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    home.fake
        .before("app", "theorem", "echo 'error: half of it'; kill -9 $$");
    let said = home.refused(1, &["app"]);
    assert!(
        said.contains("something ended the theorem of `app` after "),
        "{said}"
    );
    assert!(
        said.contains("more than 14.0 GB") && !said.contains("half of it"),
        "{said}"
    );
    home.fake
        .before("app", "theorem", "echo 'error: it is false'; exit 1");
    let output = home.prove(&["app", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let [error] = &json_of(&output)[..] else {
        panic!("{}", errors_of(&output));
    };
    assert!(
        error
            .to_string()
            .contains("\"message\":\"it is false\",\"crate\":\"app\""),
        "{error}"
    );
    assert!(!home.proofs().join("app.theorem").exists());
}

#[test]
fn prove_gives_each_crate_what_it_uses_and_the_options_that_it_is_compiled_with() {
    let home = Home::with_library("words", CHAIN);
    let _unsealed = Unsealed(&home.fake.folder);
    let more = [
        ("edition", Value::Number(2021.0)),
        ("features", Value::List(vec![text("on")])),
        ("debugAssertions", Value::Bool(false)),
    ];
    let crates = [
        crate_value("low", &["core"], &[]),
        crate_value("middle", &["std", "low"], &more),
        crate_value("app", &["core", "middle"], &[]),
    ];
    home.set_crates("app", &crates, &[]);
    let folder = home.fake.folder.join("program");
    write(&folder.join("middle/specs/Lib.antt"), "a spec");
    write(&folder.join("middle/proofs/Lib.antt"), "a proof");
    write(&folder.join("app/specs/Lib.antt"), "a spec");
    write(&folder.join("app/proofs/Lib.antt"), "a proof");
    home.succeed(&["--program", "app"]);
    let expected = [
        "contracts low",
        "contracts middle",
        "theorem low",
        "typing low",
        "theorem middle",
        "typing middle",
        "theorem app",
        "verdict app",
    ];
    assert_eq!(home.steps(), expected);

    let own = logic("COPY", "logic", &LOGIC[..4]);
    let first = |step: &str, name: &str| {
        format!("{step} --crate-name {name} --output OWN/{name}.{step} --threads 6")
    };
    let of_low = "--cfg-target aarch64-macos --edition low/2024";
    let of_middle = "--cfg-target aarch64-macos --edition middle/2021 --feature middle/on --no-debug-assertions middle";
    let core = "--interface LIB/core.interface --codegen-interface LIB/core.codegen-interface";
    let std = core.replace("/core.", "/std.");
    let library = read("--contracts", "COPY", &STANDARD_LIBRARY, "contracts");
    let running = |words: String| {
        // The interfaces of the program's own crates are in the folder of the run, whose name is another each time.
        let parts = words.split(' ').map(|word| {
            word.split_once("/crates/")
                .map_or(word, |(_, name)| name)
                .to_string()
        });
        parts.collect::<Vec<String>>().join(" ")
    };
    let low = "--interface low.rti --codegen-interface low.rtc";
    let expected = [
        (
            "contracts",
            "low",
            format!(
                "{} {of_low} --library-crates core {own} {core} --contracts COPY/core.contracts --untracked low/src/low.rs",
                first("contracts", "low")
            ),
        ),
        (
            "contracts",
            "middle",
            format!(
                "{} {of_middle} --library-crates core,os,access,heap,global,alloc,std {own} {std} {low} {library}--contracts OWN/low.contracts \
                 --antt Lib.antt=middle/specs/Lib.antt --untracked middle/src/middle.rs",
                first("contracts", "middle")
            ),
        ),
        (
            "theorem",
            "middle",
            format!(
                "{} {of_middle} {own} {std} {low} {library}--contracts OWN/low.contracts --contracts OWN/middle.contracts \
                 --antt Lib.antt=middle/proofs/Lib.antt --untracked middle/src/middle.rs",
                first("theorem", "middle")
            ),
        ),
        (
            "typing",
            "middle",
            format!(
                "{} {of_middle} {own} {library}--contracts OWN/low.contracts OWN/middle.theorem",
                first("typing", "middle")
            ),
        ),
        (
            "theorem",
            "app",
            format!(
                "{} --cfg-target aarch64-macos --edition app/2024 {own} {core} --interface middle.rti --codegen-interface middle.rtc \
                 {library}--contracts OWN/middle.contracts --antt Lib.antt=app/proofs/Lib.antt --spec Lib.antt=app/specs/Lib.antt --untracked app/src/app.rs",
                first("theorem", "app")
            ),
        ),
        (
            "verdict",
            "app",
            format!(
                "{} --cfg-target aarch64-macos --edition app/2024 {} --mir {}--bodies low.bodies --bodies middle.bodies --bodies app.bodies {}\
                 OWN/low.typing OWN/middle.typing OWN/app.theorem",
                first("verdict", "app"),
                logic("COPY", "linux_logic", &LOGIC),
                read("--bodies", "LIB", &STANDARD_LIBRARY, "bodies"),
                STANDARD_LIBRARY
                    .map(|name| format!("COPY/{name}.theorem "))
                    .concat()
            ),
        ),
    ];
    for (step, name, words) in expected {
        assert_eq!(running(home.words(step, name)), words);
    }
}

#[test]
fn prove_passes_on_what_a_crate_leaves_unproved() {
    let home = Home::with_library("unproved", &[("low", &["core"]), ("app", &["low"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let with = |fields: &str| {
        let text = fs::read_to_string(home.fake.manifest()).unwrap();
        let changed = text.replacen(
            "\"library\":false}",
            &format!("\"library\":false,{fields}}}"),
            1,
        );
        assert_ne!(changed, text);
        write(&home.fake.manifest(), changed);
    };
    with("\"sliced\":true,\"unproved\":[\"io-error\",\"more\"]");
    home.succeed(&["--program", "app"]);
    assert!(
        home.words("theorem", "low")
            .contains(" --unproved-module io-error --unproved-module more --sliced --untracked ")
    );
    assert!(
        home.words("typing", "low")
            .ends_with(" OWN/low.theorem --sliced")
    );
    assert!(
        home.words("verdict", "app")
            .ends_with(" OWN/low.theorem OWN/app.theorem"),
        "its types are checked with the program's"
    );

    // `middle` isn't sliced, and is below one that is.
    let home = Home::with_library("sliced", &[("low", &["core"]), ("app", &["low"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let text = fs::read_to_string(home.fake.manifest()).unwrap();
    let (first, last) = text.rsplit_once("\"library\":false}").unwrap();
    write(
        &home.fake.manifest(),
        format!("{first}\"library\":false,\"sliced\":true}}{last}"),
    );
    let said = home.refused(1, &["--program", "app"]);
    assert!(
        said.contains("crate `app` is `sliced`, but `low`, which it depends on, isn't"),
        "{said}"
    );
}

#[test]
fn prove_runs_only_what_an_edit_reaches() {
    let home = Home::with_library("edits", CHAIN);
    let _unsealed = Unsealed(&home.fake.folder);
    let after = |edit: &dyn Fn()| {
        home.fake.forget();
        edit();
        home.succeed(&["--program", "app"]);
        home.steps()
    };
    let source = |body: &str, promise: &str| {
        format!("pub fn low();\nstruct low;\npromise {promise}\nfn body() {{ {body} }}\n")
    };
    let all = after(&|| home.fake.write_source("low", &source("1", "a")));
    assert_eq!(all.len(), 8);
    assert_eq!(after(&|| {}), Vec::<String>::new());
    // A body: its crate is looked at again, and what comes out for others is the same.
    let body = after(&|| home.fake.write_source("low", &source("2", "a")));
    assert_eq!(
        body,
        ["contracts low", "theorem low", "typing low", "verdict app"]
    );
    // A promise: those that use the crate directly are proved again. The rest rely on none of it.
    let promise = after(&|| home.fake.write_source("low", &source("2", "b")));
    assert_eq!(
        promise,
        [
            "contracts low",
            "contracts middle",
            "theorem low",
            "typing low",
            "theorem middle",
            "typing middle",
            "verdict app"
        ]
    );
    // A proof is no part of the contracts.
    let proof = home.fake.folder.join("program/middle/proofs/Lib.antt");
    assert_eq!(after(&|| write(&proof, "a proof")), ["theorem middle"]);
    // A file that a crash has damaged is made again.
    let theorem = home.proofs().join("low.theorem");
    assert_eq!(after(&|| write(&theorem, "damaged")), ["theorem low"]);
}

#[test]
fn prove_says_what_the_theorem_of_one_crate_leaves_open() {
    let home = Home::with_library("one", CHAIN);
    let _unsealed = Unsealed(&home.fake.folder);
    let output = said(&home.succeed(&["middle"]));
    assert_eq!(
        home.steps(),
        [
            "contracts low",
            "contracts middle",
            "theorem middle",
            "typing middle"
        ]
    );
    assert_eq!(
        output,
        "this takes the contracts of these crates, and says nothing of their proofs: low\n\
         crate `middle`: proved to MIR; tested below it (the judge has no result for this vrc and its compiler)\n"
    );
    home.fake.forget();
    let output = said(&home.succeed(&["app"]));
    // Its types are checked too, since no verdict follows that would do it.
    assert_eq!(home.steps(), ["contracts app", "theorem app", "typing app"]);
    assert!(home.proofs().join("app.crate.typing").exists());
    assert!(output.starts_with("this takes the contracts of these crates, and says nothing of their proofs: low, middle\n"), "{output}");
}

#[test]
fn prove_tells_of_the_judge_only_what_is_true_of_these_programs() {
    let home = Home::with_library("judged", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let toolchain = home.fake.folder.join("toolchain");
    let hash = |name: &str| sha256::hex(&fs::read(toolchain.join("bin").join(name)).unwrap());
    let result = |compiler: &str, vrc: &str| {
        let fields = [
            ("commit", "0123456789abcdef"),
            ("tier", "change"),
            ("compiler", compiler),
            ("vrc", vrc),
        ];
        let fields: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("\"{name}\": \"{value}\""))
            .collect();
        write(
            &toolchain.join("judged.json"),
            format!("{{{}}}", fields.join(", ")),
        );
        said(&home.succeed(&["app"]))
    };
    let (compiler, vrc) = (hash("rattle"), hash("vrc"));
    let known = result(&compiler, &vrc);
    assert!(
        known.ends_with(
            "crate `app`: proved to MIR; tested below it (judge result 0123456789ab, change)\n"
        ),
        "{known}"
    );
    // The translator is in `vrc`, so a result of an earlier one says nothing of this one.
    for other in [result("another", &vrc), result(&compiler, "another")] {
        assert!(
            other.contains("the judge has no result for this vrc and its compiler"),
            "{other}"
        );
    }
}

/// A program that ends with this number.
fn app(number: u64) -> Crate {
    let mut own = Crate::new("app");
    own.function(
        "main",
        Builder::new(&[], ty::u8()).give(constant(ty::u8(), number)),
    );
    own
}

#[test]
fn prove_builds_the_program_of_the_mir_that_was_checked() {
    let home = Home::with_library("program", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    write(&home.fake.sources("app").join("app.bodies"), app(3).file());
    home.give(5, 3);
    let output = said(&home.succeed(&["--program", "app"]));
    assert!(
        output.contains("program `app`: proved to MIR; tested below it"),
        "{output}"
    );
    let built = home.fake.folder.join("program/build/proved/app");
    assert_eq!(Command::new(&built).status().unwrap().code(), Some(5));

    // The build has other MIR of `main`, so its tests say nothing of this program.
    let other = home.prove(&["--program", "app", "--compare"]);
    assert_eq!(other.status.code(), Some(1));
    assert!(
        errors_of(&other)
            .contains("`app::main` has other MIR in the verdict than `vrc build` makes of it"),
        "{}",
        errors_of(&other)
    );
    home.give(5, 5);
    let out = home.fake.folder.join("elsewhere/app");
    let same = said(&home.succeed(&[
        "--program",
        "app",
        "--compare",
        "--release",
        "--out",
        out.to_str().unwrap(),
    ]));
    assert!(
        same.contains("1 items have the MIR that `vrc build` makes of them"),
        "{same}"
    );
    assert_eq!(Command::new(&out).status().unwrap().code(), Some(5));

    // One bit of the file is enough to refuse it.
    let mut damaged = checked_program(&[app(5)], &runs(&hints(&[app(5)])));
    damaged[20] ^= 1;
    home.give_file(&damaged);
    let said = home.refused(1, &["--program", "app"]);
    assert!(said.contains("it changed since it was written"), "{said}");
}

/// What the compiler says of the axioms of a verdict: these functions of `app`, with their contracts.
fn axioms(functions: &[(&str, &str)]) -> String {
    let each = functions.iter().map(|(name, contract)| {
        format!("axiom app::{name}, of the symbol `{name}`\n    // Its type is `fn() -> i32`.\n    safe fn {name}() -> i32\n        ensures {{ {contract} }};\n\n")
    });
    let each: String = each.collect();
    format!("this verdict is conditional\n\n{each}No theorem covers the executable.\n")
}

/// The file of a program with these functions of macOS, which it doesn't call.
fn with_imports(names: &[&str]) -> Vec<u8> {
    let mut own = app(5);
    for name in names {
        let mut crossing = Crossing::import(&format!("app::{name}"), &[], ty::u8());
        crossing.symbol = Some(name.to_string());
        own.cross(&crossing);
    }
    checked_program(&[own], &runs(&hints(&[app(5)])))
}

/// A program with a verdict that takes axioms.
fn with_axioms(name: &str, paths: &[&str], list: &str) -> Home {
    let home = Home::with_library(name, &[("app", &["core"])]);
    home.set_crates("app", &[crate_value("app", &["core"], &[])], paths);
    write(&home.proofs().join("given.axioms"), list);
    home
}

#[test]
fn prove_takes_only_the_axioms_that_someone_has_accepted() {
    let first = axioms(&[("getpid", "a")]);
    let home = with_axioms("axioms", &["app::getpid", "app::clock::*"], &first);
    home.give_file(&with_imports(&["getpid"]));
    let _unsealed = Unsealed(&home.fake.folder);
    let file = home.fake.manifest().with_file_name("axioms.txt");
    let program = home.fake.folder.join("program/build/proved/app");
    let refused = |words: &[&str]| {
        let output = home.prove(&[&["--program", "app"], words].concat());
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(said(&output), "", "it claims nothing");
        errors_of(&output)
    };

    // Without a file, all of the list is new.
    let new = refused(&[]);
    for line in first.lines() {
        assert!(new.contains(&format!("\n+{line}\n")), "{new}");
    }
    assert!(new.contains("other axioms than axioms.txt has, so it doesn't count"));
    assert!(!file.exists() && !program.exists());
    let words = home.words("verdict", "app");
    assert!(
        words.contains(" --mir --axiom app::getpid --axiom app::clock::* "),
        "{words}"
    );
    assert!(!home.words("theorem", "app").contains("--axiom"));

    // To write the file is no success, even if there is nothing to write.
    home.fake.forget();
    let accepted = refused(&["--accept"]);
    assert!(accepted.contains("axioms.txt has the axioms of this verdict now. Read each of them"));
    assert_eq!(fs::read_to_string(&file).unwrap(), first);
    let again = refused(&["--accept"]);
    assert!(
        again.contains("axioms.txt had the axioms of this verdict before"),
        "{again}"
    );
    assert!(!program.exists());

    let output = home.succeed(&["--program", "app"]);
    assert_eq!(home.steps(), Vec::<String>::new());
    assert!(
        said(&output).contains(
            "this is only true if the contracts of these foreign functions are, which axioms.txt has: app::getpid\n\
             program `app`: proved to MIR; tested below it"
        ),
        "{}",
        said(&output)
    );
    assert!(program.exists());

    // Another contract, and one more function
    let second = axioms(&[("getpid", "b"), ("getppid", "c")]);
    write(&home.proofs().join("given.axioms"), &second);
    fs::remove_file(home.proofs().join("app.verdict.axioms")).unwrap();
    let changed = refused(&[]);
    assert_eq!(
        home.steps(),
        ["verdict app"],
        "its list is a part of what it gives"
    );
    for line in [
        "-        ensures { a };",
        "+        ensures { b };",
        "+axiom app::getppid, of the symbol `getppid`",
    ] {
        assert!(changed.contains(&format!("\n{line}\n")), "{changed}");
    }
    assert!(!changed.contains("\n+axiom app::getpid,"), "{changed}");
    assert_eq!(fs::read_to_string(&file).unwrap(), first);

    // Without foreign functions there is nothing to accept.
    fs::remove_file(home.proofs().join("given.axioms")).unwrap();
    home.give(5, 5);
    home.set_crates("app", &[crate_value("app", &["core"], &[])], &[]);
    let old = refused(&[]);
    assert!(
        old.contains("\n-axiom app::getpid, of the symbol `getpid`\n"),
        "{old}"
    );
    assert!(
        refused(&["--accept"]).contains("axioms.txt is gone, since this verdict takes no axioms")
    );
    assert!(!file.exists());
    let output = said(&home.succeed(&["--program", "app"]));
    assert!(
        output.starts_with("program `app`: proved to MIR"),
        "{output}"
    );
}

#[test]
fn prove_refuses_a_program_that_calls_c_by_what_is_no_axiom() {
    let list = axioms(&[("getpid", "a"), ("getppid", "b")]);
    let home = with_axioms("calls", &["app"], &list);
    let _unsealed = Unsealed(&home.fake.folder);
    let program = home.fake.folder.join("program/build/proved/app");
    write(&home.fake.manifest().with_file_name("axioms.txt"), &list);
    let refused = |names: &[&str]| {
        home.give_file(&with_imports(names));
        let said = home.refused(1, &["--program", "app"]);
        assert!(!program.exists());
        said
    };
    let forged = |name: &str| {
        format!(
            "error: the source has a static that is like the compiler's record of how `app::{name}` crosses to C."
        )
    };
    let more = refused(&["getppid", "write", "getpid", "abort"]);
    let places = ["abort", "write"].map(|name| more.find(&forged(name)));
    assert!(places[0].is_some() && places[0] < places[1], "{more}");
    assert_eq!(more.matches("error: ").count(), 2, "{more}");
    // The same function twice, as the axiom says it only once
    let twice = refused(&["getppid", "getpid", "getpid"]);
    assert!(twice.contains(&forged("getpid")), "{twice}");
    let fewer = refused(&["getppid"]);
    assert!(
        fewer.contains("the contract of `app::getpid` is an axiom of this verdict, but its MIR doesn't say how to call that"),
        "{fewer}"
    );
    home.give_file(&with_imports(&["getppid", "getpid"]));
    home.succeed(&["--program", "app"]);

    // Without axioms, a verdict claims the most.
    fs::remove_file(&program).unwrap();
    fs::remove_file(home.fake.manifest().with_file_name("axioms.txt")).unwrap();
    home.set_crates("app", &[crate_value("app", &["core"], &[])], &[]);
    let none = refused(&["getpid"]);
    assert!(none.contains(&forged("getpid")), "{none}");
}

#[test]
fn prove_says_where_a_function_is_that_a_verdict_refuses() {
    let home = with_axioms("refused-functions", &["app::getpid"], "");
    let _unsealed = Unsealed(&home.fake.folder);
    let source = home.fake.sources("app");
    write(
        &source.join("ffi.rs"),
        "// fn callback() {}\nfn callback() {}\npub extern \"C\" fn callback() {}\nunsafe extern \"C\" {\n    safe fn getppid();\n    safe fn twice();\n}\nfn twice() {}\n",
    );
    // No module, so the compiler doesn't read it.
    write(&source.join("latin.rs"), b"fn callback() {} // \xff");
    let errors = [
        "a proved program with foreign code can't have `app::ffi::callback`, since foreign code may call it, and more",
        "a proved program with foreign code can't have `core::ExternFn`, since a pointer to a C function has no contract",
        // There is no blank line between those of this kind.
        "the program takes the contract of `app::ffi::getppid` as an axiom, and no `--axiom` allows that\nerror: the program takes \
         the contract of `app::ffi::getpid` as an axiom, and no `--axiom` allows that",
        "the program needs `app::twice`, which is foreign or which its crate's theorem leaves out\n    more advice",
        "the program needs `app::made_by_a_macro`, which is foreign or which its crate's theorem leaves out",
        "something else is wrong with `app::twice`",
    ];
    let errors: String = errors
        .iter()
        .map(|error| format!("error: {error}\n\n"))
        .collect();
    let hook = home.proofs().join("verdict.sh");
    let script = format!("cat >&2 <<'END'\n{errors}found 7 errors\nEND\nexit 1");
    write(&hook, script);
    let ffi = source.strip_prefix(home.fake.manifest().parent().unwrap());
    let ffi = ffi.unwrap().join("ffi.rs").display().to_string();
    let advice = |name: &str| {
        format!(
            "note: if it is foreign and its contract is true, add `{name}` to `axioms` in the manifest. Nothing checks such a contract\n"
        )
    };
    let expected = [
        format!("callback`, since foreign code may call it, and more\n  --> {ffi}:3:19\n\n"),
        "a pointer to a C function has no contract\n\n".to_string(),
        format!(
            "`app::ffi::getppid` as an axiom, and no `--axiom` allows that\n  --> {ffi}:5:13\n{}error: ",
            advice("app::ffi::getppid")
        ),
        format!(
            "`app::ffi::getpid` as an axiom, and no `--axiom` allows that\n{}\n",
            advice("app::ffi::getpid")
        ),
        format!(
            "leaves out\n    more advice\n  --> {ffi}:6:13\nnote: or at {ffi}:8:4\n{}\n",
            advice("app::twice")
        ),
        format!("leaves out\n{}\n", advice("app::made_by_a_macro")),
        "something else is wrong with `app::twice`\n\nfound 7 errors".to_string(),
    ];
    let said = home.refused(1, &["--program", "app"]);
    for part in &expected {
        assert!(said.contains(part), "{part}{said}");
    }

    let output = home.prove(&["--program", "app", "--json"]);
    let lines = json_of(&output);
    assert_eq!(lines.len(), 7);
    let field = |line: usize, name: &str| lines[line].get(name).cloned();
    assert_eq!(field(0, "file"), Some(text(&ffi)));
    assert_eq!(field(0, "line"), Some(Value::Number(3.0)));
    assert_eq!(field(1, "file"), Some(Value::Null));
    assert_eq!(field(2, "line"), Some(Value::Number(5.0)));
    assert_eq!(field(3, "file"), Some(Value::Null));
    let Some(Value::Text(message)) = field(2, "message") else {
        panic!("it has a message");
    };
    assert!(
        message.ends_with(advice("app::ffi::getppid").trim_end()),
        "{message}"
    );
}

#[test]
fn prove_says_which_foreign_contracts_the_theorem_of_a_crate_takes() {
    let home = Home::with_library("foreign-crate", &[("low", &["core"]), ("app", &["low"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let mut low = Crate::new("low");
    low.import("low::getpid", &[], ty::u8());
    write(&home.fake.sources("low").join("low.bodies"), low.file());
    let taken =
        "this takes the contracts of these foreign functions, which nothing checks: low::getpid\n";
    assert!(said(&home.succeed(&["low"])).starts_with(taken));
    assert!(!said(&home.succeed(&["app"])).contains("foreign"));
}

#[test]
fn prove_works_on_a_copy_of_the_library_that_is_whole() {
    let home = Home::with_library("copy", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    home.succeed(&["app"]);
    let copy = home.proofs().join("library");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode(&copy.join("logic/deep")),
        0o755,
        "a worktree with this in it can be removed"
    );
    fs::remove_dir_all(&copy).unwrap();

    let _stored = Unsealed(&home.stored());
    let theorem = home.stored().join("core.theorem");
    fs::set_permissions(&theorem, fs::Permissions::from_mode(0o644)).unwrap();
    write(&theorem, "damaged");
    let said = home.refused(1, &["app"]);
    assert!(
        said.contains("is damaged: core.theorem isn't what it was")
            && said.contains("vrc prove --library --again"),
        "{said}"
    );
    assert!(!copy.exists());
    home.succeed(&["--library", "--again"]);
    home.succeed(&["app"]);
}

#[test]
fn prove_finds_the_proofs_of_a_release_beside_its_compiler() {
    let home = Home::with_library("release", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let stored = home.stored();
    fs::set_permissions(&stored, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&stored, home.fake.folder.join("toolchain/proofs")).unwrap();
    home.succeed(&["app"]);
    fs::remove_dir_all(home.proofs()).unwrap();
    fs::rename(home.fake.folder.join("toolchain/proofs"), &stored).unwrap();
    home.succeed(&["app"]);
}

#[test]
fn prove_refuses_what_it_can_not_do() {
    let home = Home::new("refused", CHAIN);
    let _unsealed = Unsealed(&home.fake.folder);
    let cases: [(&[&str], &str); 9] = [
        (
            &[],
            "it needs the name of a crate, `--program NAME` or `--library`",
        ),
        (&["app", "--library"], "only one of these"),
        (&["app", "--program", "app"], "only one of these"),
        (
            &["app", "--compare"],
            "`--compare` goes only with `--program`",
        ),
        (
            &["app", "--accept"],
            "`--accept` goes only with `--program`",
        ),
        (&["app", "--again"], "`--again` goes only with `--library`"),
        (
            &["--library", "--out", "x"],
            "`--out` goes only with `--program`",
        ),
        (
            &["--program", "app", "--again"],
            "`--again` goes only with `--library`",
        ),
        (&["app", "--trial"], "there is no option `--trial`"),
    ];
    for (words, reason) in cases {
        let said = home.refused(2, words);
        assert!(said.contains(reason), "{words:?}: {said}");
    }
    let cases: [(&[&str], &str); 5] = [
        (
            &["app"],
            "the standard library isn't proved yet with this compiler",
        ),
        (&["core"], "`core` is a crate of the standard library"),
        (&["other"], "the manifest has no crate `other`"),
        (
            &["--program", "low"],
            "the program of this manifest is `app`, and not `low`",
        ),
        (&["--program", "other"], "the manifest has no crate `other`"),
    ];
    for (words, reason) in cases {
        let said = home.refused(1, words);
        assert!(said.contains(reason), "{words:?}: {said}");
    }
    home.set_crates(
        "app",
        &[crate_value("app", &["core"], &[])],
        &["app::ffi::*", "Prim.Axiom.lem"],
    );
    let said = home.refused(1, &["--program", "app"]);
    assert!(
        said.contains("`axioms` has `Prim.Axiom.lem`, which is an axiom of the logic"),
        "{said}"
    );
    home.set_crates("app", &[crate_value("app", &["core"], &[])], &[]);
    let linked = fs::read_to_string(home.fake.manifest()).unwrap();
    let linked = linked.replace("\"frameworks\":[]", "\"frameworks\":[\"Metal\"]");
    write(&home.fake.manifest(), linked);
    let said = home.refused(1, &["--program", "app"]);
    assert!(
        said.contains("the program `app` has something under `link`"),
        "{said}"
    );
    home.set_crates(
        "app",
        &[crate_value(
            "app",
            &["core"],
            &[("library", Value::Bool(true))],
        )],
        &[],
    );
    let said = home.refused(1, &["--program", "app"]);
    assert!(
        said.contains("the program `app` has no main, so there is no verdict of it"),
        "{said}"
    );
}

#[test]
fn prove_refuses_official_files_that_it_does_not_know() {
    let changes = BTreeMap::from([
        (
            "library/os/BUILD.bazel",
            (
                "sliced = True",
                "axioms = [\"a\"]",
                "this vrc doesn't know its field `axioms`",
            ),
        ),
        (
            "library/std/BUILD.bazel",
            (
                "//library/heap",
                "//library/arena",
                "it depends on crates that aren't in the standard library",
            ),
        ),
        (
            "bazel/BUILD.bazel",
            (
                "//logic/types",
                "@other//logic",
                "has the unknown library @other//logic",
            ),
        ),
        (
            "antt/BUILD.bazel",
            ("\"std\"", "\"more\"", "has the unknown library //antt:std"),
        ),
    ]);
    let home = Home::new("unknown", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let official = home.official();
    for (path, (before, after, reason)) in changes {
        let path = official.join(path);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(before));
        write(&path, text.replace(before, after));
        let said = home.refused(1, &["--library"]);
        assert!(said.contains(reason), "{said}");
        write(&path, text);
    }
    fs::rename(official.parent().unwrap(), home.folder.join("moved")).unwrap();
    let said = home.refused(1, &["--library"]);
    assert!(
        said.contains("To get it, run: node chain/fetch.ts"),
        "{said}"
    );
}

/// Has a step of the program wait until a test has seen that it runs. Gives the file with the number of its process.
fn hold(home: &Home, step: &str) -> PathBuf {
    let running = home.folder.join("running");
    let hook = format!("echo $$ > {}; sleep 50", running.display());
    home.fake.before("app", step, &hook);
    running
}

#[test]
fn prove_leaves_no_compiler_behind_when_it_is_killed() {
    let home = Home::with_library("killed", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let running = hold(&home, "theorem");
    let mut vrc = home
        .command(&["app"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    until("the theorem runs", || {
        fs::read_to_string(&running).is_ok_and(|text| text.ends_with('\n'))
    });
    let process = fs::read_to_string(&running).unwrap().trim().to_string();
    let runs = || {
        Command::new("/bin/kill")
            .args(["-0", &process])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(runs());
    vrc.kill().unwrap();
    vrc.wait().unwrap();
    until("the compiler is gone", || !runs());
    // Whoever is next takes the lock over.
    fs::remove_file(home.fake.sources("app").join("theorem.sh")).unwrap();
    assert!(home.lock().is_symlink());
    home.succeed(&["app"]);
}

#[test]
fn prove_does_not_keep_what_was_made_while_something_changed() {
    let home = Home::with_library("changed", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let sources = home.fake.sources("app");
    let cases = [
        (
            format!("echo '// more' >> {}", sources.join("app.rs").display()),
            "its files changed during the step `theorem`. Run this again",
        ),
        (
            "echo '# more' >> \"$0\"".to_string(),
            "the toolchain changed while it was used. Run this again",
        ),
    ];
    for (hook, reason) in cases {
        home.fake.before("app", "theorem", &hook);
        let said = home.refused(1, &["app"]);
        assert!(said.contains(reason), "{said}");
        for end in ["theorem", "theorem.made", "theorem.took", "theorem.cache"] {
            assert!(
                !home.proofs().join(format!("app.crate.{end}")).exists(),
                "{end}"
            );
        }
        fs::remove_file(sources.join("theorem.sh")).unwrap();
    }
    // That was another compiler now, so nothing that the first one made counts, also not the copy of the library.
    let said = home.refused(1, &["app"]);
    assert!(
        said.contains("isn't proved yet with this compiler"),
        "{said}"
    );
    home.succeed(&["--library"]);
    home.fake.forget();
    home.succeed(&["app"]);
    assert_eq!(home.steps(), ["contracts app", "theorem app", "typing app"]);
    let about = fs::read_to_string(home.proofs().join("library/library.json")).unwrap();
    let compiler = home
        .stored()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(about.contains(&format!("\"compiler\":\"{compiler}\"")));
}

#[test]
fn prove_repeats_what_the_compiler_said_of_a_result() {
    let home = Home::with_library("notes", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    // The verdict has the theorem of the program as its last input, so its hook is beside that.
    write(
        &home.proofs().join("verdict.sh"),
        "echo 'note: this verdict is for a limit' >&2",
    );
    for steps in [2, 0] {
        home.fake.forget();
        let said = errors_of(&home.succeed(&["--program", "app"]));
        assert_eq!(home.steps().len(), steps);
        assert_eq!(
            said.matches("note: this verdict is for a limit\n").count(),
            1,
            "{said}"
        );
    }
}

#[test]
fn prove_runs_the_compiler_within_limits_and_with_no_variables() {
    let home = Home::with_library("limits", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let [variables, parent] = ["variables", "parent"].map(|name| home.folder.join(name));
    let hook = format!(
        "/usr/bin/env > {}; /bin/ps -o command= -p $PPID > {}",
        variables.display(),
        parent.display()
    );
    home.fake.before("app", "theorem", &hook);
    home.succeed(&["app"]);
    let variables = fs::read_to_string(variables).unwrap();
    // The shell sets these itself.
    let is_own = |line: &str| {
        ["PWD=", "SHLVL=", "_="]
            .iter()
            .any(|own| line.starts_with(own))
    };
    assert!(variables.lines().all(is_own), "{variables}");
    let parent = fs::read_to_string(parent).unwrap();
    assert!(
        parent.contains("/usr/bin/env -i /usr/sbin/taskpolicy -m 13351 "),
        "{parent}"
    );
}

#[test]
fn prove_takes_a_crate_whose_root_is_beside_the_manifest() {
    let home = Home::with_library("beside", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let folder = home.fake.folder.join("program");
    write(&folder.join("app.rs"), "pub fn app();\nstruct app;\n");
    write(&folder.join("proofs/Lib.antt"), "a proof");
    write(&folder.join("app.bodies"), app(5).file());
    home.set_crates(
        "app",
        &[crate_value("app", &["core"], &[("root", text("app.rs"))])],
        &[],
    );
    // What it writes itself is in the same folder.
    home.succeed(&["--program", "app"]);
    assert_eq!(home.steps(), ["theorem app", "verdict app"]);
    assert!(
        home.words("theorem", "app")
            .ends_with(" --antt Lib.antt=proofs/Lib.antt --untracked app.rs")
    );
    home.fake.forget();
    home.succeed(&["--program", "app"]);
    assert_eq!(home.steps(), Vec::<String>::new());
}

#[test]
fn prove_waits_for_more_memory_for_a_large_crate_and_holds_the_lock_for_its_contracts() {
    let home = Home::with_library("large", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let library = [("library", Value::Bool(true))];
    home.set_crates("app", &[crate_value("app", &["core"], &library)], &[]);
    let source = |lines: usize| format!("pub fn app();\nstruct app;\n{}", "\n".repeat(lines - 2));
    let memory = |pages: &str| {
        write(
            &home.folder.join("memory"),
            ENOUGH.replace("1000000", pages),
        )
    };
    // 6.6 GB are enough for each step of a crate with 3,000 lines.
    memory("200000");
    home.fake.write_source("app", &source(3000));
    home.succeed(&["app"]);
    assert_eq!(home.steps(), ["contracts app", "theorem app", "typing app"]);
    assert!(home.words("theorem", "app").contains(" --threads 6 "));
    let holds = || {
        home.fake
            .log()
            .iter()
            .filter(|line| line.starts_with("hold "))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        holds(),
        ["hold for vrc prove: theorem of app, told nothing"]
    );

    home.fake.forget();
    home.fake.write_source("app", &source(3001));
    let waiting = home.start_until(&["app"], "waiting for 7.5 GB of memory");
    assert_eq!(home.steps(), Vec::<String>::new());
    memory("300000");
    home.says("waiting for 12.5 GB of memory");
    assert_eq!(home.steps(), ["contracts app"]);
    memory("1000000");
    home.ended(waiting);
    assert!(home.words("theorem", "app").contains(" --threads 4 "));
    assert_eq!(
        holds(),
        ["contracts", "theorem"]
            .map(|step| format!("hold for vrc prove: {step} of app, told nothing"))
    );
}

#[test]
fn prove_copes_with_what_a_killed_run_has_left_read_only() {
    let home = Home::new("left", &[("app", &["core"])]);
    let _unsealed = Unsealed(&home.fake.folder);
    let hook = home.official().join("library/std/src/theorem.sh");
    write(&hook, "exit 1");
    home.refused(1, &["--library"]);
    let seal =
        |folder: &Path| build_command(Command::new("/bin/chmod").args(["-R", "a-w"]).arg(folder));
    // It was ended just before the last step, when it had made all of this read-only.
    let partial = home.stored().with_extension("partial");
    seal(&partial);
    fs::remove_file(&hook).unwrap();
    home.fake.forget();
    home.succeed(&["--library"]);
    assert_eq!(home.steps(), ["contracts std", "theorem std", "typing std"]);

    // Another was ended while it copied the library.
    let copy = home.proofs().join("library.partial");
    write(&copy.join("logic/deep/file"), "a part");
    seal(&copy);
    home.succeed(&["app"]);
    assert!(!copy.exists());

    // Something has written to the copy since it was checked.
    let theorem = home.proofs().join("library/core.contracts");
    let whole = fs::read(&theorem).unwrap();
    fs::set_permissions(&theorem, fs::Permissions::from_mode(0o644)).unwrap();
    write(&theorem, "damaged");
    home.succeed(&["app"]);
    assert_eq!(fs::read(&theorem).unwrap(), whole);
}

#[test]
fn prove_names_the_library_below_a_crate_that_uses_it_only_through_others() {
    let home = Home::with_library(
        "through",
        &[
            ("low", &["core"]),
            ("middle", &["low"]),
            ("app", &["middle"]),
        ],
    );
    let _unsealed = Unsealed(&home.fake.folder);
    home.succeed(&["middle"]);
    let words = home.words("contracts", "middle");
    assert!(
        words.contains(" --library-crates core --logic-hashes "),
        "{words}"
    );
    assert!(
        words.contains("--contracts COPY/core.contracts --contracts OWN/low.contracts --untracked"),
        "{words}"
    );
}
