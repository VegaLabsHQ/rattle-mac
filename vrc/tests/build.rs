//! `vrc build` and `vrc run` with a compiler that is a shell script, which gives MIR that was written by hand. The translator,
//! clang and the linker are the real ones.

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread::sleep;
use std::time::{Duration, Instant};
use support::bodies::Crate;
use support::build::Builder;
use support::encode::{Code, WRAPPING, binary, constant, function, id, rvalue, ty};
use support::{
    Borrower, Fake, Unsealed, crate_value, errors_of, folder, json_of, manifest, paths_in, succeed,
    until, write,
};
use vrc::json::{Value, parse};
use vrc::lock::OutputLock;
use vrc::manifest::Target;
use vrc::pins::{apple_tools, tools_for};

/// How many functions the library has. They make several modules.
const FUNCTIONS: u8 = 200;

/// The exit code of the program if the first function gives this. The others give their numbers.
fn exit_code(first: u8) -> i32 {
    let sum = (1..FUNCTIONS).fold(first, u8::wrapping_add);
    i32::from(sum)
}

/// The MIR of a crate with many functions.
fn library(first: u8) -> Vec<u8> {
    let mut own = Crate::new("library");
    for number in 0..FUNCTIONS {
        let value = if number == 0 { first } else { number };
        let mut it = Builder::new(&[], ty::u8());
        let value = it.set(ty::u8(), rvalue::operand(constant(ty::u8(), value.into())));
        own.function(&format!("f{number}"), it.give(value));
    }
    own.file()
}

/// The MIR of a program that adds up what those give.
fn app(main: &str) -> Vec<u8> {
    let mut own = Crate::new("app");
    own.used = vec![("library".to_string(), id("library"))];
    let mut it = Builder::new(&[], ty::u8());
    let mut sum = constant(ty::u8(), 0);
    for number in 0..FUNCTIONS {
        let callee = function(id(&format!("library::f{number}")), &[]);
        let value = it.call(ty::u8(), callee, &[]);
        let next = rvalue::binary(binary::add(WRAPPING), ty::u8(), sum, value);
        sum = it.set(ty::u8(), next);
    }
    own.function(main, it.give(sum));
    own.file()
}

fn home() -> String {
    std::env::var("HOME").unwrap()
}

/// Makes the program, whose first function gives 1.
fn program(name: &str) -> Fake {
    let fake = Fake::new(
        name,
        &[("library", &["core"]), ("app", &["core", "library"])],
    );
    fake.compile_runtime("start.c");
    write(&fake.sources("app").join("app.bodies"), app("main"));
    edit(&fake, 1);
    fake
}

/// Has the first function give something else.
fn edit(fake: &Fake, first: u8) {
    write(
        &fake.sources("library").join("library.bodies"),
        library(first),
    );
}

fn built(fake: &Fake, words: &[&str]) -> Output {
    let output = fake.vrc(words);
    assert!(output.status.success(), "{}", errors_of(&output));
    output
}

/// Where a program goes that is built with no other options.
fn usual(fake: &Fake) -> PathBuf {
    fake.folder.join("program/build/dev/app")
}

/// What a build has done.
#[derive(Debug, PartialEq)]
struct Counts {
    /// Steps of the front end that weren't in the store
    steps: f64,
    /// Modules that weren't
    modules: f64,
    /// All modules
    all: f64,
}

/// Builds the program with these options, and gives what was done.
fn counts(fake: &Fake, options: &[&str]) -> Counts {
    let file = fake.folder.join("timings.json");
    let words = [&["build", "--timings", file.to_str().unwrap()], options].concat();
    built(fake, &words);
    let Value::Object(fields) = parse(&fs::read_to_string(file).unwrap()).unwrap() else {
        panic!("the timings are no object");
    };
    let names: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
    let expected =
        "start frontEnd translation modules linking stepsRun steps modulesCompiled modulesInAll";
    assert_eq!(names.join(" "), expected);
    let number = |name: &str| match fields.iter().find(|(own, _)| own == name) {
        Some((_, Value::Number(number))) => *number,
        other => panic!("{other:?}"),
    };
    assert_eq!(number("steps"), 4.0);
    assert!(number("modulesInAll") >= 4.0);
    Counts {
        steps: number("stepsRun"),
        modules: number("modulesCompiled"),
        all: number("modulesInAll"),
    }
}

#[test]
fn a_program_runs_with_its_arguments_and_ends_as_it_would_alone() {
    let fake = program("build-run");
    let output = fake.vrc(&["run", "--", "--json", "two words"]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "--json\ntwo words\n"
    );
    assert_eq!(
        output.status.code(),
        Some(exit_code(1)),
        "{}",
        errors_of(&output)
    );
    let output = fake.vrc(&["run", "--release", "--", "signal"]);
    assert_eq!(output.status.signal(), Some(4), "{}", errors_of(&output));
    assert!(fake.folder.join("program/build/release/app").exists());
}

#[test]
fn an_edit_compiles_one_module_again() {
    let fake = program("build-edit");
    let first = counts(&fake, &[]);
    assert_eq!((first.steps, first.modules), (4.0, first.all));
    let done = |steps: f64, modules: f64| Counts {
        steps,
        modules,
        all: first.all,
    };
    assert_eq!(counts(&fake, &[]), done(0.0, 0.0));
    edit(&fake, 77);
    assert_eq!(counts(&fake, &[]), done(2.0, 1.0));
    assert_eq!(fake.vrc(&["run"]).status.code(), Some(exit_code(77)));
    // This is still in the store.
    edit(&fake, 1);
    assert_eq!(counts(&fake, &[]), done(0.0, 0.0));
    assert_eq!(fake.vrc(&["run"]).status.code(), Some(exit_code(1)));
}

/// What the compiler writes beside the MIR of a crate gets to LLVM.
#[test]
fn what_a_function_borrows_is_in_its_module() {
    let fake = program("build-references");
    let mut library = Borrower::new("library");
    for number in 0..FUNCTIONS {
        let mut it = Builder::new(&[], ty::u8());
        let value = library.call(&mut it);
        library.own.function(&format!("f{number}"), it.give(value));
    }
    library.write(&fake, "library", true);
    counts(&fake, &[]);
    library.write(&fake, "library", false);
    let Counts { steps, modules, .. } = counts(&fake, &[]);
    assert_eq!(steps, 2.0, "the library is checked again");
    assert!(modules > 0.0, "its modules are the same");
}

/// The first bytes of all objects in the store, each once.
fn kinds_of_objects(fake: &Fake) -> Vec<Vec<u8>> {
    let files = paths_in(&fake.store().join("objects"))
        .into_iter()
        .flat_map(|entry| paths_in(&entry));
    let mut kinds: Vec<Vec<u8>> = files
        .map(|file| fs::read(file).unwrap()[..4].to_vec())
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

#[test]
fn what_decides_an_object_is_in_its_key() {
    const MACHINE_CODE: [u8; 4] = [0xcf, 0xfa, 0xed, 0xfe];
    const BITCODE: [u8; 4] = [0xde, 0xc0, 0x17, 0x0b];
    let fake = program("build-keys");
    let all = counts(&fake, &[]).all;
    assert_eq!(kinds_of_objects(&fake), [MACHINE_CODE]);
    let none_was_there = Counts {
        steps: 0.0,
        modules: all,
        all,
    };
    // For a release, the linker makes the machine code, so the objects are LLVM's own.
    assert_eq!(counts(&fake, &["--release"]), none_was_there);
    assert_eq!(kinds_of_objects(&fake), [MACHINE_CODE, BITCODE]);
    let manifest = fs::read_to_string(fake.manifest()).unwrap();
    write(&fake.manifest(), manifest.replace("14.4", "15.0"));
    assert_eq!(counts(&fake, &[]), none_was_there);
}

#[test]
fn the_variables_of_the_user_change_nothing() {
    let fake = program("build-variables");
    fake.before("app", "bodies", "env > \"$folder/variables\"\n");
    let build = |store: &str, out: &str| {
        let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
        command.arg("build").arg("--manifest").arg(fake.manifest());
        command.arg("--store").arg(fake.folder.join(store));
        command.arg("--out").arg(fake.folder.join(out));
        command
    };
    support::succeed(&mut build("first", "plain"));
    // This would have clang not optimize at all.
    let variables = [("CCC_OVERRIDE_OPTIONS", "# O0"), ("OF_THE_USER", "yes")];
    support::succeed(build("second", "changed").envs(variables));
    let [plain, changed] =
        ["plain", "changed"].map(|name| fs::read(fake.folder.join(name)).unwrap());
    assert!(plain == changed);
    let seen = fs::read_to_string(fake.folder.join("toolchain/variables")).unwrap();
    assert!(!seen.contains("OF_THE_USER"), "{seen}");
}

#[test]
fn the_bytes_depend_on_nothing_but_the_program() {
    // Each has a store of its own, and is in another folder.
    let fakes = ["build-same-one", "build-same-many"].map(program);
    for level in [&[][..], &["--release"]] {
        let programs = fakes.each_ref().map(|fake| {
            let jobs = if fake.folder.ends_with("build-same-one") {
                "1"
            } else {
                "15"
            };
            let out = fake.folder.join("out/program");
            let words = [
                &["build", "--jobs", jobs, "--out", out.to_str().unwrap()],
                level,
            ]
            .concat();
            built(fake, &words);
            fs::read(out).unwrap()
        });
        assert!(programs[0] == programs[1], "{level:?}");
    }
}

/// Runs a program that comes with Xcode, and gives what it says.
fn said_by_xcode(name: &str, arguments: &[&Path]) -> String {
    let mut command = Command::new("xcrun");
    let output = command.arg(name).args(arguments).output().unwrap();
    assert!(output.status.success(), "{}", errors_of(&output));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_debug_information_goes_beside_the_program() {
    let fake = program("build-dsym");
    for level in [&["build"][..], &["build", "--release"]] {
        let out = fake.folder.join(format!("out{}/program", level.len()));
        let folder = out.with_file_name("program.dSYM");
        let words = [level, &["--out", out.to_str().unwrap()]].concat();
        edit(&fake, 1);
        built(&fake, &words);
        assert!(!folder.exists());
        let alone = fs::read(&out).unwrap();
        write(&folder.join("left"), "from an earlier build");
        built(&fake, &[&words[..], &["--dsym"]].concat());
        assert!(fs::read(&out).unwrap() == alone, "{level:?}");
        let info = folder.join("Contents/Resources/DWARF/app");
        assert!(info.exists() && !folder.join("left").exists());
        // This is how a tool knows that they belong together.
        let id = |path: &Path| {
            let said = said_by_xcode("dwarfdump", &[Path::new("--uuid"), path]);
            said.split(' ').nth(1).unwrap().to_string()
        };
        assert_eq!(id(&out), id(&info));
        let names = said_by_xcode("dwarfdump", &[&info]);
        // Nothing is left of the library's functions in a release, since each only gives a number.
        let functions = ["app::main", "library::f7"];
        for name in &functions[..functions.len() + 1 - level.len()] {
            assert!(
                names.contains(&format!("DW_AT_name\t(\"{name}\")")),
                "{level:?}: no {name}"
            );
        }
        // It still belongs to the program if a build changes nothing, and otherwise it doesn't.
        built(&fake, &words);
        assert!(info.exists());
        edit(&fake, 2);
        built(&fake, &words);
        let left = [".program.lock", "program"].map(|name| out.with_file_name(name));
        assert_eq!(paths_in(out.parent().unwrap()), left);
    }
}

/// The options of the linker that have a path of the store could be split there.
#[test]
fn the_path_of_the_store_can_have_a_comma() {
    let fake = program("build-comma");
    let out = fake.folder.join("program/build/release/app");
    let build = |store: &str| {
        let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
        command.args(["build", "--release", "--dsym", "--manifest"]);
        command.arg(fake.manifest()).arg("--store");
        support::succeed(command.arg(fake.folder.join(store)));
        fs::read(&out).unwrap()
    };
    assert!(build("plain") == build("with,comma"));
}

/// C finds the arguments after the last one with a name elsewhere than the others.
#[test]
fn a_function_of_c_with_any_number_of_arguments_gets_them() {
    let fake = program("build-variadic");
    let mut own = Crate::new("app");
    let fcntl = own.import("fcntl", &[ty::i32(), ty::i32(), ty::i32()], ty::i32());
    let mut it = Builder::new(&[], ty::u8());
    let arguments = [5, 6, 42].map(|number| constant(ty::i32(), number));
    let value = it.call(ty::i32(), function(fcntl, &[]), &arguments);
    let code = it.set(
        ty::u8(),
        rvalue::truncating_cast(ty::i32(), ty::u8(), value),
    );
    own.function("main", it.give(code));
    write(&fake.sources("app").join("app.bodies"), own.file());
    let output = fake.vrc(&["run"]);
    assert_eq!(output.status.code(), Some(42), "{}", errors_of(&output));
}

/// Runs a program whose `main` calls a function that calls itself without end, and gives how it has ended. `finish` makes the result
/// of the value that each call gives. If the program is still there after a minute, it is killed.
fn recursion(
    name: &str,
    options: &[&str],
    finish: impl Fn(&mut Builder, Code) -> Code,
) -> Option<i32> {
    let fake = program(name);
    let mut own = Crate::new("app");
    let mut it = Builder::new(&[], ty::u8());
    let value = it.call(ty::u8(), function(id("app::again"), &[]), &[]);
    let value = finish(&mut it, value);
    let again = own.function("again", it.give(value));
    let mut it = Builder::new(&[], ty::u8());
    let value = it.call(ty::u8(), function(again, &[]), &[]);
    own.function("main", it.give(value));
    write(&fake.sources("app").join("app.bodies"), own.file());
    let mut child = fake.start(options);
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(60) {
        sleep(Duration::from_millis(5));
    }
    // This does nothing if it has ended.
    child.kill().unwrap();
    child.wait().unwrap().code()
}

/// If a function that ends with a call gave up its frame before that, this one would be an endless loop.
#[test]
fn a_function_that_calls_itself_without_end_runs_out_of_stack() {
    let ended = recursion("build-recursion", &["run"], |_, value| value);
    assert_eq!(ended, Some(99));
}

/// LLVM can add up what the calls of such a function give in a loop, and then no call takes any stack.
#[test]
fn an_endless_recursion_that_combines_values_ends_in_a_release_too() {
    let ended = recursion("build-recursion-sum", &["run", "--release"], |it, value| {
        let one = constant(ty::u8(), 1);
        it.set(
            ty::u8(),
            rvalue::binary(binary::xor(), ty::u8(), value, one),
        )
    });
    assert_eq!(ended, Some(99));
}

#[test]
fn a_program_that_stays_the_same_stays_in_place() {
    let fake = program("build-in-place");
    let place = || fs::metadata(usual(&fake)).unwrap().ino();
    built(&fake, &["build"]);
    let before = place();
    built(&fake, &["build"]);
    assert_eq!(place(), before);
    edit(&fake, 2);
    built(&fake, &["build"]);
    assert_ne!(place(), before);
    let hidden = [".app.lock", "app"].map(|name| usual(&fake).with_file_name(name));
    assert_eq!(paths_in(usual(&fake).parent().unwrap()), hidden);
}

/// Has a step of the library wait until a file is there.
fn wait_in_library(fake: &Fake) {
    fake.before(
        "library",
        "bodies",
        "while [ ! -f \"$folder/go\" ]; do sleep 0.01; done\n",
    );
}

fn go_on(fake: &Fake) {
    write(&fake.folder.join("toolchain/go"), "");
}

#[test]
fn builds_of_one_output_run_one_after_the_other() {
    let fake = program("build-lock");
    wait_in_library(&fake);
    let first = fake.start(&["build"]);
    until("the first build has started", || fake.log().len() > 1);
    let mut second = fake.start(&["build"]);
    // Another output doesn't have to wait.
    let mut other = fake.start(&["build", "--release"]);
    sleep(Duration::from_millis(300));
    assert!(second.try_wait().unwrap().is_none());
    until("the build of another output has started", || {
        fake.started()
            .iter()
            .filter(|step| *step == "bodies library")
            .count()
            == 2
    });
    go_on(&fake);
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success(), "{}", errors_of(&first));
    let second = second.wait_with_output().unwrap();
    assert!(second.status.success());
    let said = errors_of(&second);
    let waited = format!(
        "vrc: waiting for another build of {}: the process ",
        usual(&fake).display()
    );
    assert!(said.starts_with(&waited), "{said}");
    assert!(
        said.contains(", 0 of "),
        "it finds all in the store: {said}"
    );
    // As long as the second one ran, it could be just writing this.
    let id = fs::read_to_string(usual(&fake).with_file_name(".app.lock")).unwrap();
    let mut numbers = id.trim_end().split('|');
    assert!(numbers.all(|number| number.parse::<u64>().is_ok()), "{id}");
    assert!(other.wait().unwrap().success());
}

/// Both need the same step at the same time. The second one doesn't wait until the first has it, and does it again.
#[test]
fn two_worktrees_that_share_a_store_do_not_wait_for_each_other() {
    let fakes = ["build-worktree-one", "build-worktree-other"].map(program);
    // The commands beside a source count as a part of it, so both have them.
    fakes.iter().for_each(wait_in_library);
    let [one, other] = &fakes;
    go_on(other);
    let build = |fake: &Fake, store: &str| {
        let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
        command.arg("build").arg("--manifest").arg(fake.manifest());
        command.arg("--store").arg(one.folder.join(store));
        command
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut first = build(one, "store");
    until("the first build is in a step", || {
        one.started().contains(&"bodies library".to_string())
    });
    let second = build(other, "store").wait_with_output().unwrap();
    assert!(second.status.success(), "{}", errors_of(&second));
    assert!(
        first.try_wait().unwrap().is_none(),
        "the first one still runs"
    );
    go_on(one);
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success(), "{}", errors_of(&first));
    for output in [first, second] {
        assert!(!errors_of(&output).contains("waiting"));
    }
    let programs = fakes.each_ref().map(|fake| fs::read(usual(fake)).unwrap());
    assert!(
        build(one, "store-alone")
            .wait_with_output()
            .unwrap()
            .status
            .success()
    );
    let alone = fs::read(usual(one)).unwrap();
    assert!(programs.iter().all(|program| *program == alone));
}

#[test]
fn the_lock_of_a_build_that_is_killed_goes_to_the_next() {
    let fake = program("build-killed-owner");
    wait_in_library(&fake);
    let mut first = fake.start(&["build"]);
    until("the first build has started", || fake.log().len() > 1);
    let second = fake.start(&["build"]);
    sleep(Duration::from_millis(100));
    // This is `kill -9`.
    first.kill().unwrap();
    first.wait().unwrap();
    go_on(&fake);
    let second = second.wait_with_output().unwrap();
    assert!(second.status.success(), "{}", errors_of(&second));
    assert_eq!(fake.vrc(&["run"]).status.code(), Some(exit_code(1)));
}

/// What the linker has written into a program for the system.
fn load_commands(program: &Path) -> String {
    let tools = apple_tools(&home()).unwrap();
    let mut command = Command::new(tools.clang.with_file_name("otool"));
    let output = command.arg("-l").arg(program).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_oldest_system_is_that_of_the_manifest_also_if_it_changes_while_a_build_waits() {
    let fake = program("build-system");
    wait_in_library(&fake);
    let first = fake.start(&["build"]);
    until("the first build has started", || fake.log().len() > 1);
    let second = fake.start(&["build"]);
    sleep(Duration::from_millis(200));
    let old = fs::read_to_string(fake.manifest()).unwrap();
    write(&fake.manifest(), old.replace("14.4", "15.0"));
    go_on(&fake);
    assert!(first.wait_with_output().unwrap().status.success());
    let second = second.wait_with_output().unwrap();
    assert!(second.status.success(), "{}", errors_of(&second));
    let commands = load_commands(&usual(&fake));
    assert!(commands.contains("minos 15.0\n"), "{commands}");
    // The stack of the first thread, which is 64 MiB
    assert!(commands.contains("stacksize 67108864\n"), "{commands}");
    write(&fake.manifest(), old);
    built(&fake, &["build"]);
    assert!(load_commands(&usual(&fake)).contains("minos 14.4\n"));
}

#[test]
fn a_build_that_has_waited_uses_the_toolchain_that_is_there_then() {
    let fake = program("build-toolchain");
    built(&fake, &["build"]);
    fake.forget();
    let lock = OutputLock::take(&usual(&fake), |owner| panic!("{owner} has the lock")).unwrap();
    let mut waiting = fake.start(&["build"]);
    let (mut said, mut errors) = (
        String::new(),
        BufReader::new(waiting.stderr.take().unwrap()),
    );
    while !said.contains("vrc: waiting for another build of ") {
        assert!(errors.read_line(&mut said).unwrap() > 0, "{said}");
    }
    // Somebody builds another compiler meanwhile.
    let compiler = fake.folder.join("toolchain/bin/rattle");
    let script = fs::read_to_string(&compiler).unwrap();
    write(&compiler, script + "# another\n");
    drop(lock);
    errors.read_to_string(&mut said).unwrap();
    assert!(waiting.wait().unwrap().success(), "{said}");
    // The store has nothing of that one, so it has to run.
    assert!(!fake.started().is_empty(), "{said}");
}

#[test]
fn builds_that_are_killed_harm_no_later_one() {
    const KILLED: u8 = 20;
    let fake = program("build-killed");
    // The first build also has macOS look at `vrc` for the first time.
    built(&fake, &["build"]);
    edit(&fake, 99);
    let start = Instant::now();
    built(&fake, &["build"]);
    let time = start.elapsed();
    for number in 0..KILLED {
        // Each has something to compile, and is killed at another moment.
        edit(&fake, 100 + number);
        let mut build = fake.start(&["build"]);
        sleep(time * u32::from(number) / u32::from(KILLED));
        build.kill().unwrap();
        build.wait().unwrap();
    }
    edit(&fake, 200);
    assert_eq!(fake.vrc(&["run"]).status.code(), Some(exit_code(200)));
    assert_eq!(
        paths_in(&fake.store().join("running")),
        [fake.store().join("running/gate")]
    );
    for entry in fake.entries() {
        for file in paths_in(&entry) {
            let hash = translate::sha256::hex(&fs::read(&file).unwrap());
            assert_eq!(file.file_stem().unwrap().to_str(), Some(hash.as_str()));
        }
    }
    let clean = program("build-not-killed");
    edit(&clean, 200);
    built(&clean, &["build"]);
    assert!(fs::read(usual(&fake)).unwrap() == fs::read(usual(&clean)).unwrap());
}

#[test]
fn a_program_can_be_beside_its_sources() {
    let fake = program("build-beside");
    let sources = fake.sources("app");
    let crates = [
        crate_value(
            "library",
            &["core"],
            &[("root", Value::Text("../../library/src/library.rs".into()))],
        ),
        crate_value(
            "app",
            &["core", "library"],
            &[("root", Value::Text("app.rs".into()))],
        ),
    ];
    let own = sources.join("vrc.json");
    write(&own, manifest("app", &crates));
    let build = || {
        let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
        // With no other words, this takes the manifest that is here.
        command.arg("build").arg("--store").arg(fake.store());
        let output = command
            .args(["--out", "app", "--dsym"])
            .current_dir(&sources)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", errors_of(&output));
        errors_of(&output)
    };
    build();
    let said = build();
    assert!(
        said.contains("(0 of 4 steps"),
        "what a build writes is no source: {said}"
    );
}

#[test]
fn a_sanitizer_that_there_is_not() {
    let fake = program("build-refused");
    let output = fake.vrc(&["build", "--sanitize", "memory"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        errors_of(&output),
        "vrc build: `--sanitize` takes `address` or `thread`, and not `memory`\n"
    );
}

#[test]
fn what_the_translator_refuses_is_an_error() {
    let fake = program("build-no-main");
    write(&fake.sources("app").join("app.bodies"), app("other"));
    let output = fake.vrc(&["build", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let lines = json_of(&output);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0]
            .to_string()
            .contains("the crate `app` has no `main`"),
        "{}",
        lines[0]
    );
}

#[test]
fn only_what_the_program_needs_is_built() {
    let crates: [(&str, &[&str]); 4] = [
        ("unused", &["core"]),
        ("low", &["core"]),
        ("library", &["low"]),
        ("app", &["library"]),
    ];
    let fake = Fake::new("build-needed", &crates);
    // The MIR of these crates is no MIR, so this fails, but only after the front end.
    let output = fake.vrc(&["build"]);
    assert_eq!(output.status.code(), Some(1));
    let steps = ["bodies", "interface"]
        .map(|step| ["app", "library", "low"].map(|name| format!("{step} {name}")));
    assert_eq!(fake.started(), steps.concat());
}

#[test]
fn an_output_that_is_a_folder_stays() {
    let fake = program("build-folder");
    fs::create_dir_all(usual(&fake).join("deep")).unwrap();
    let output = fake.vrc(&["build"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        errors_of(&output).contains("app: Is a directory"),
        "{}",
        errors_of(&output)
    );
    assert!(usual(&fake).join("deep").exists());
}

#[test]
fn a_program_of_the_tools_with_another_byte_is_refused() {
    let own = apple_tools(&home()).unwrap();
    let tools = own.clang.ancestors().nth(4).unwrap();
    let home = folder("pins-home-changed");
    let _unsealed = Unsealed(&home);
    let copy = home
        .join(".vega/toolchains")
        .join(tools.file_name().unwrap());
    fs::create_dir_all(&copy).unwrap();
    // On APFS this takes no space. Nobody compares the files of the SDK, so there is none.
    succeed(
        Command::new("/bin/cp")
            .arg("-cR")
            .args([tools.join("files.txt"), tools.join("tc")])
            .arg(&copy),
    );
    let found = || apple_tools(home.to_str().unwrap());
    assert_eq!(found().unwrap().hash, own.hash);
    for path in [
        "tc/usr/bin/ld",
        "tc/usr/lib/libtapi.dylib",
        "tc/usr/lib/clang/21/include/stddef.h",
    ] {
        let path = copy.join(path);
        let right = fs::read(&path).unwrap();
        let mut wrong = right.clone();
        *wrong.last_mut().unwrap() ^= 1;
        fs::write(&path, &wrong).unwrap();
        let said = found().err().unwrap();
        let hashes = [&wrong, &right].map(|bytes| translate::sha256::hex(bytes));
        let expected = format!("{} has SHA-256 {}, and ", path.display(), hashes[0]);
        assert!(said.starts_with(&expected), "{said}");
        assert!(said.contains(&format!(" says {}. ", hashes[1])), "{said}");
        assert!(said.ends_with("run: node pins/apple.ts"), "{said}");
        fs::write(&path, &right).unwrap();
    }
    found().unwrap();
}

#[test]
fn another_copy_of_the_tools_is_refused() {
    let home = folder("pins-home");
    let refusal = || apple_tools(home.to_str().unwrap()).err().unwrap();
    assert!(
        refusal().contains("files.txt: No such file or directory"),
        "{}",
        refusal()
    );
    assert!(refusal().ends_with("run: node pins/apple.ts"));
    let own = apple_tools(&self::home()).unwrap();
    let tools = own.clang.ancestors().nth(4).unwrap();
    let copy = tools.file_name().unwrap();

    // The SDK of iOS is another copy, which only iOS needs.
    let without = folder("pins-home-without-ios");
    let toolchains = without.join(".vega/toolchains");
    fs::create_dir_all(&toolchains).unwrap();
    std::os::unix::fs::symlink(tools, toolchains.join(copy)).unwrap();
    let found = |target| tools_for(target, without.to_str().unwrap()).map(|tools| tools.hash);
    assert_eq!(found(Target::Aarch64Macos).as_ref(), Ok(&own.hash));
    for target in [Target::Aarch64Ios, Target::Aarch64IosSimulator] {
        let said = found(target).unwrap_err();
        assert!(said.ends_with("run: node pins/ios.ts"), "{said}");
    }
    write(
        &home.join(".vega/toolchains").join(copy).join("files.txt"),
        "another",
    );
    let found = translate::sha256::hex(b"another");
    assert!(
        refusal().contains(&format!(
            "has SHA-256 {found}, and not the pinned {}",
            own.hash
        )),
        "{}",
        refusal()
    );
}
