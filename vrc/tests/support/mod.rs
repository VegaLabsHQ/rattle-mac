//! What the tests share: a toolchain whose compiler is a shell script, and programs for it.

#![allow(dead_code)]

#[path = "../../../translate/tests/support/bodies.rs"]
pub mod bodies;
#[path = "../../../translate/tests/support/build.rs"]
pub mod build;
#[path = "../../../translate/tests/support/encode.rs"]
pub mod encode;

use bodies::{Crate, Function};
use build::Builder;
use encode::{Code, constant, copy, function, place, rvalue, statement, ty};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use vrc::json::{Value, parse};
use vrc::manifest::STANDARD_LIBRARY;
use vrc::pins::apple_tools;

/// Longer than anything here takes, also on a busy computer.
const DEADLINE: Duration = Duration::from_secs(60);

/// An empty folder for one test.
pub fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if path.exists() {
        // A test that was killed may have left folders that are read-only.
        drop(Unsealed(&path));
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

/// A folder in which a test makes others read-only. However the test ends, they can be written then. Otherwise nobody could
/// remove the worktree that they are in.
pub struct Unsealed<'a>(pub &'a Path);

impl Drop for Unsealed<'_> {
    fn drop(&mut self) {
        let status = Command::new("/bin/chmod")
            .args(["-R", "u+w"])
            .arg(self.0)
            .status();
        // A second panic would hide what the first one says.
        assert!(std::thread::panicking() || status.is_ok_and(|status| status.success()));
    }
}

/// Writes a file, and makes the folders that it is in.
pub fn write(path: &Path, text: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Runs a program that must not fail.
pub fn succeed(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?} said:\n{}",
        errors_of(&output)
    );
}

/// Runs a program that must neither fail nor say anything.
pub fn build_command(command: &mut Command) {
    let output = command.output().unwrap();
    let said = errors_of(&output);
    assert!(
        output.status.success() && said.is_empty(),
        "{command:?} said:\n{said}"
    );
}

/// Waits until something is so.
pub fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < DEADLINE, "waited too long until {what}");
        sleep(Duration::from_millis(5));
    }
}

/// A crate of a program, as a manifest has it.
pub fn crate_value(name: &str, dependencies: &[&str], more: &[(&str, Value)]) -> Value {
    let text = |text: &str| Value::Text(text.to_string());
    let list = |names: &[&str]| Value::List(names.iter().map(|name| text(name)).collect());
    let mut fields = vec![
        ("name", text(name)),
        ("root", text(&format!("{name}/src/{name}.rs"))),
        ("dependencies", list(dependencies)),
        ("edition", Value::Number(2024.0)),
        ("features", list(&[])),
        ("env", Value::Object(Vec::new())),
        ("debugAssertions", Value::Bool(true)),
        ("library", Value::Bool(false)),
    ];
    for (name, value) in more {
        let own = fields.iter_mut().find(|(own, _)| own == name);
        own.expect("a crate has this field").1 = value.clone();
    }
    object(fields)
}

/// An object with these fields.
pub fn object(fields: Vec<(&str, Value)>) -> Value {
    let named = |(name, value): (&str, Value)| (name.to_string(), value);
    Value::Object(fields.into_iter().map(named).collect())
}

/// The text of a manifest that links nothing to its crates.
pub fn manifest(program: &str, crates: &[Value]) -> String {
    let nothing = || Value::List(Vec::new());
    let link = vec![
        ("c", nothing()),
        ("frameworks", nothing()),
        ("archives", nothing()),
        ("bundle", Value::Null),
    ];
    linked_manifest(program, crates, object(link))
}

/// The text of a manifest with this `link`.
pub fn linked_manifest(program: &str, crates: &[Value], link: Value) -> String {
    let fields = vec![
        ("format", Value::Number(1.0)),
        ("program", Value::Text(program.to_string())),
        ("target", Value::Text("aarch64-macos".to_string())),
        ("minimumSystem", Value::Text("14.4".to_string())),
        ("crates", Value::List(crates.to_vec())),
        ("link", link),
        ("axioms", Value::List(Vec::new())),
    ];
    object(fields).to_string()
}

/// A toolchain with a compiler that is a script, a store, and a program in the folder `program`.
pub struct Fake {
    /// Where all of it is
    pub folder: PathBuf,
}

impl Fake {
    /// Makes one that has a program of these crates, each with the names of those that it uses. The last one is the program.
    pub fn new(name: &str, crates: &[(&str, &[&str])]) -> Self {
        let folder = folder(name);
        let toolchain = folder.join("toolchain");
        for library in STANDARD_LIBRARY {
            for kind in ["interface", "codegen-interface"] {
                let text = format!("the {kind} of {library}\n");
                write(&toolchain.join(format!("library/{library}.{kind}")), text);
            }
            let bodies = bodies::Crate::new(library).file();
            write(&toolchain.join(format!("library/{library}.bodies")), bodies);
        }
        // What the compiler writes of a crate whose test has nothing else for it.
        let nothing = bodies::Crate::new("nothing").references(false, &[]);
        write(&toolchain.join("no.references"), nothing);
        for own in ["runtime", "harness"] {
            fs::create_dir(toolchain.join(own)).unwrap();
        }
        write(
            &toolchain.join("manifest.json"),
            r#"{"format":1,"development":true}"#,
        );
        let compiler = toolchain.join("bin/rattle");
        write(&compiler, include_str!("rattle.sh"));
        fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
        // It finds the toolchain by where it is, so a link to it would do no good.
        fs::hard_link(env!("CARGO_BIN_EXE_vrc"), toolchain.join("bin/vrc")).unwrap();

        let fake = Fake { folder };
        let mut values = Vec::new();
        for (name, dependencies) in crates {
            values.push(crate_value(name, dependencies, &[]));
            fake.write_source(
                name,
                &format!("pub fn {name}();\nstruct {name};\nfn body() {{}}\n"),
            );
        }
        let (program, _) = crates.last().unwrap();
        fake.write_manifest(program, &values);
        fake
    }

    /// Compiles this file of `support` as the runtime of the toolchain.
    pub fn compile_runtime(&self, source: &str) {
        self.compile_runtime_as(source, "start.o");
    }

    /// Compiles this file of `support` to this object of the runtime.
    pub fn compile_runtime_as(&self, source: &str, object: &str) {
        let tools = apple_tools(&std::env::var("HOME").unwrap()).unwrap();
        let mut clang = Command::new(&tools.clang);
        clang.arg("-isysroot").arg(&tools.sdk);
        clang.args(["-mmacosx-version-min=14.4", "-c", "-o"]);
        clang.arg(self.folder.join("toolchain/runtime").join(object));
        let support = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support");
        build_command(clang.arg(support.join(source)));
    }

    /// The path of the program's manifest.
    pub fn manifest(&self) -> PathBuf {
        self.folder.join("program/vrc.json")
    }

    /// The folder of the store.
    pub fn store(&self) -> PathBuf {
        self.folder.join("store")
    }

    /// Writes the manifest of the program.
    pub fn write_manifest(&self, program: &str, crates: &[Value]) {
        write(&self.manifest(), manifest(program, crates));
    }

    /// The folder with the sources of a crate.
    pub fn sources(&self, name: &str) -> PathBuf {
        self.folder.join("program").join(name).join("src")
    }

    /// Writes the root module of a crate.
    pub fn write_source(&self, name: &str, text: &str) {
        write(&self.sources(name).join(format!("{name}.rs")), text);
    }

    /// Has the compiler run these shell commands before it writes the outputs of a step for a crate.
    pub fn before(&self, name: &str, step: &str, commands: &str) {
        write(&self.sources(name).join(format!("{step}.sh")), commands);
    }

    /// The command that runs `vrc` with these words, for the program and the store of this toolchain.
    pub fn command(&self, words: &[&str]) -> Command {
        let (first, rest) = words.split_first().unwrap();
        let mut command = Command::new(self.folder.join("toolchain/bin/vrc"));
        command.arg(first).arg("--store").arg(self.store());
        command.arg("--manifest").arg(self.manifest()).args(rest);
        command
    }

    /// Runs `vrc` with these words.
    pub fn vrc(&self, words: &[&str]) -> Output {
        self.command(words).output().unwrap()
    }

    /// Starts `vrc` with these words, and doesn't wait for it.
    pub fn start(&self, words: &[&str]) -> Child {
        let mut command = self.command(words);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().unwrap()
    }

    /// Runs `vrc` with these words, which has to succeed, and gives the lines that the compiler has logged meanwhile.
    pub fn logged(&self, words: &[&str]) -> Vec<String> {
        self.forget();
        let output = self.vrc(words);
        assert!(output.status.success(), "{}", errors_of(&output));
        self.log()
    }

    /// The steps that the compiler has started while `vrc` ran with these words, in the order of their names.
    pub fn steps(&self, words: &[&str]) -> Vec<String> {
        self.logged(words);
        self.started()
    }

    /// The steps that the compiler has logged the start of, in the order of their names.
    pub fn started(&self) -> Vec<String> {
        let log = self.log();
        let started = log.iter().filter_map(|line| line.strip_prefix("start "));
        let mut steps: Vec<String> = started.map(str::to_string).collect();
        steps.sort();
        steps
    }

    /// The command line that a step got last.
    pub fn words(&self, step: &str, name: &str) -> String {
        let file = self.folder.join(format!("toolchain/words-{step}-{name}"));
        fs::read_to_string(file).unwrap().trim_end().to_string()
    }

    /// The lines that the compiler has logged.
    pub fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.folder.join("toolchain/log")).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    /// Empties the log of the compiler.
    pub fn forget(&self) {
        write(&self.folder.join("toolchain/log"), "");
    }

    /// How many modules and C files the store has objects of.
    pub fn objects(&self) -> usize {
        paths_in(&self.store().join("objects")).len()
    }

    /// The folders of the store's entries, in order.
    pub fn entries(&self) -> Vec<PathBuf> {
        let kinds = ["interfaces", "bodies", "tests", "objects"];
        let mut all: Vec<PathBuf> = kinds
            .iter()
            .flat_map(|kind| paths_in(&self.store().join(kind)))
            .collect();
        all.sort();
        all
    }
}

/// A crate with a function that borrows a byte, so that what LLVM is told depends on the file beside the MIR.
pub struct Borrower {
    pub own: Crate,
    reads: u64,
}

impl Borrower {
    pub fn new(name: &str) -> Self {
        let mut own = Crate::new(name);
        let mut it = Builder::new(&[ty::non_null()], ty::u8());
        let value = it.set(ty::u8(), rvalue::load(place(copy(0), ty::u8(), &[])));
        let reads = own.function("reads", it.give(value));
        Borrower { own, reads }
    }

    /// Has another function call it with a byte of its own, and gives that byte, which is 0.
    pub fn call(&self, it: &mut Builder) -> Code {
        let (at, value) = (it.variable(ty::non_null()), it.variable(ty::u8()));
        let byte = place(copy(at), ty::u8(), &[]);
        it.add(statement::with_storage(
            at,
            ty::u8(),
            &[
                statement::store(byte, constant(ty::u8(), 0)),
                statement::call(value, function(self.reads, &[]), &[copy(at)]),
            ],
        ));
        copy(value)
    }

    /// Writes both files of the crate, which has the word `unsafe` or doesn't.
    pub fn write(&self, fake: &Fake, name: &str, has_unsafe: bool) {
        let pointees = Function {
            parameters: vec![ty::u8()],
            result: ty::unit(),
            ..Function::default()
        };
        let beside = self
            .own
            .references(has_unsafe, &[(self.reads, vec![1], pointees)]);
        let folder = fake.sources(name);
        write(&folder.join(format!("{name}.bodies")), self.own.file());
        write(&folder.join(format!("{name}.references")), beside);
    }
}

/// What is in a folder, in order. Nothing if there is no such folder.
pub fn paths_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    paths
}

/// The first line of each `vrc` in a toolchain that somebody works on.
pub const DEVELOPMENT: &str = "vrc: this toolchain is in development, and is no release\n";

/// What a program wrote to its standard error, without the line that every `vrc` starts with here.
pub fn errors_of(output: &Output) -> String {
    let said = String::from_utf8(output.stderr.clone()).unwrap();
    said.strip_prefix(DEVELOPMENT).unwrap_or(&said).to_string()
}

/// The lines of JSON that a program wrote.
pub fn json_of(output: &Output) -> Vec<Value> {
    let text = String::from_utf8(output.stdout.clone()).unwrap();
    text.lines().map(|line| parse(line).unwrap()).collect()
}
