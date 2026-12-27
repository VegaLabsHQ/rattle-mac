//! `vrc test` with a compiler that is a shell script. The programs that call the tests are MIR that was written by hand, and C code in
//! place of the runtime does what each test is for.

mod support;

use std::fs;
use std::process::{Command, Output};
use support::bodies::Crate;
use support::build::Builder;
use support::encode::{constant, function, id, ty};
use support::{Borrower, Fake, crate_value, errors_of, folder, json_of, paths_in, until, write};
use vrc::json::Value;
use vrc::testing::{Ending, Expected, Runner, problem_of, read_list};

/// Why each test of the crate `app` ends as it does is in `support/tests.c`. The last word of `panics` is a text in hexadecimal.
const LIST: &str = "\
1 app::returns
2 app::fails
3 app::panics
3 app::should_panic panics 
3 app::should_say_7 panics 69732037
3 app::should_say_8 panics 69732038
1 app::should_not_return panics 00
4 app::overflows
5 app::exits
0 app::never_runs ignored
7 app::has_no_input
8 app::has_its_own_variables
90 app::does_io
";

/// What a person sees of them.
const REPORT: &str = "\
ok      app::returns
FAILED  app::fails: returned an error
Error: 3

FAILED  app::panics: panicked
on the way
panicked at src/lib.rs:3:5:
the number is 7

ok      app::should_panic
ok      app::should_say_7
FAILED  app::should_say_8: panicked without the expected message
on the way
panicked at src/lib.rs:3:5:
the number is 7

FAILED  app::should_not_return: didn't panic
nobody sees what a test writes that passes

FAILED  app::overflows: ran out of room
fatal: the stack overflowed

FAILED  app::exits: status 0

ignored app::never_runs
ok      app::has_no_input
ok      app::has_its_own_variables
ok      app::does_io
";

/// The MIR of a program that ends with what `call_test` gives.
fn calls(name: &str, has_io: bool) -> Vec<u8> {
    let mut own = Crate::new(name);
    let call_test = own.import("call_test", &[ty::i32()], ty::u8());
    let mut it = Builder::new(&[], ty::u8());
    let argument = constant(ty::i32(), has_io.into());
    let code = it.call(ty::u8(), function(call_test, &[]), &[argument]);
    own.function("main", it.give(code));
    own.file()
}

/// Makes a program whose crate `app` has these tests. It uses the crate `low`, and the crate `above` uses it.
fn program(name: &str, list: &str) -> Fake {
    let crates: [(&str, &[&str]); 3] = [
        ("low", &["core"]),
        ("app", &["core", "low"]),
        ("above", &["app"]),
    ];
    let fake = Fake::new(name, &crates);
    fake.compile_runtime("tests.c");
    for own in ["low", "app"] {
        let bodies = Crate::new(own).file();
        write(&fake.sources(own).join(format!("{own}.bodies")), bodies);
    }
    write(&fake.sources("app").join("app.tests"), list);
    let harness = fake.folder.join("toolchain/harness");
    for (root, own, has_io) in [
        ("plain", "app_tests", false),
        ("with_io", "app_io_tests", true),
    ] {
        write(
            &harness.join(format!("{root}.rt")),
            "pub fn main\nstruct None\n",
        );
        write(&harness.join(format!("{own}.bodies")), calls(own, has_io));
    }
    fake
}

/// Runs `vrc test` for the crate `app` with these options.
fn test(fake: &Fake, options: &[&str]) -> Output {
    test_of(fake, "app", options)
}

fn test_of(fake: &Fake, name: &str, options: &[&str]) -> Output {
    let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
    command
        .args(["test", name])
        .arg("--store")
        .arg(fake.store());
    command.arg("--manifest").arg(fake.manifest());
    command.args(options).output().unwrap()
}

fn text_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn each_way_to_end_is_told_as_the_official_runner_tells_it() {
    let fake = program("harness-report", LIST);
    let output = test(&fake, &[]);
    let said = errors_of(&output);
    assert_eq!(text_of(&output), REPORT, "{said}");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        said.contains("vrc: 6 passed, 6 failed, 1 ignored in "),
        "{said}"
    );
}

/// What the compiler writes beside the MIR of a tested crate gets to LLVM too.
#[test]
fn what_a_function_of_a_tested_crate_borrows_is_in_its_module() {
    let fake = program("harness-references", "1 app::returns\n");
    let app = Borrower::new("app");
    let mut calls = Crate::new("app_tests");
    calls.used = vec![("app".to_string(), id("app"))];
    let call_test = calls.import("call_test", &[ty::i32()], ty::u8());
    let mut it = Builder::new(&[], ty::u8());
    app.call(&mut it);
    let own = constant(ty::i32(), 0);
    let code = it.call(ty::u8(), function(call_test, &[]), &[own]);
    calls.function("main", it.give(code));
    let harness = fake.folder.join("toolchain/harness");
    write(&harness.join("app_tests.bodies"), calls.file());
    let objects = [true, false].map(|has_unsafe| {
        app.write(&fake, "app", has_unsafe);
        let output = test(&fake, &[]);
        assert!(output.status.success(), "{}", errors_of(&output));
        fake.objects()
    });
    assert!(objects[1] > objects[0], "its modules are the same");
}

/// The text in this field of a line of JSON, or nothing.
fn field<'a>(line: &'a Value, name: &str) -> &'a str {
    match line.get(name) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

fn seconds_of(line: &Value) -> f64 {
    match line.get("seconds") {
        Some(Value::Number(seconds)) => *seconds,
        other => panic!("{other:?}"),
    }
}

#[test]
fn another_program_gets_a_line_of_json_for_each_test() {
    let fake = program("harness-json", LIST);
    let output = test(&fake, &["--json"]);
    assert_eq!(output.status.code(), Some(1));
    let lines = json_of(&output);
    let told: Vec<String> = lines
        .iter()
        .map(|line| {
            let fields = ["test", "result", "reason"].map(|name| field(line, name));
            fields.join(" ").trim_end().to_string()
        })
        .collect();
    let expected = [
        "app::returns pass",
        "app::fails fail returned an error",
        "app::panics fail panicked",
        "app::should_panic pass",
        "app::should_say_7 pass",
        "app::should_say_8 fail panicked without the expected message",
        "app::should_not_return fail didn't panic",
        "app::overflows fail ran out of room",
        "app::exits fail status 0",
        "app::never_runs ignored",
        "app::has_no_input pass",
        "app::has_its_own_variables pass",
        "app::does_io pass",
    ];
    assert_eq!(told, expected);
    let written = "on the way\npanicked at src/lib.rs:3:5:\nthe number is 7\n";
    assert_eq!(field(&lines[2], "output"), written);
    assert_eq!(lines[0].get("output"), None);
    assert!((0.0..60.0).contains(&seconds_of(&lines[0])));
    assert_eq!(lines[9].get("seconds"), None, "it didn't run");
}

/// The results of a crate with these tests, as lines of JSON.
fn results(name: &str, list: &str, options: &[&str]) -> Vec<Value> {
    let fake = program(name, list);
    let output = test(&fake, &[&["--json"], options].concat());
    let lines = json_of(&output);
    assert!(!lines.is_empty(), "{}", errors_of(&output));
    lines
}

#[test]
fn a_test_that_does_not_end_is_ended_with_what_it_has_started() {
    let lines = results(
        "harness-late",
        "6 app::waits\n1 app::returns\n",
        &["--seconds", "1"],
    );
    assert_eq!(field(&lines[0], "reason"), "timed out");
    assert!(seconds_of(&lines[0]) >= 1.0);
    assert_eq!(field(&lines[1], "result"), "pass");
    let left = field(&lines[0], "output").trim_end();
    let left = left.strip_prefix("left ").unwrap();
    until("the other process has ended", || {
        let mut signal = Command::new("/bin/kill");
        let output = signal.args(["-0", left]).output().unwrap();
        !output.status.success()
    });
}

#[test]
fn nobody_waits_for_what_a_test_leaves() {
    let lines = results("harness-left", "12 app::leaves_a_process\n", &[]);
    assert_eq!(field(&lines[0], "result"), "pass");
    assert!(seconds_of(&lines[0]) < 8.0, "{}", lines[0]);
}

#[test]
fn the_results_are_in_the_order_of_the_list() {
    let list =
        "13 app::slow\n1 app::quick\n0 app::ignored ignored\n13 app::also_slow\n1 app::last\n";
    let lines = results("harness-order", list, &["--jobs", "4"]);
    let names: Vec<&str> = lines.iter().map(|line| field(line, "test")).collect();
    let listed = read_list(list).unwrap();
    assert_eq!(
        names,
        listed
            .iter()
            .map(|test| test.name.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_test_may_take_only_so_much_memory() {
    const LIST: &str = "10 app::takes_96_mib\n1 app::returns\n";
    let lines = results("harness-memory", LIST, &[]);
    assert_eq!(field(&lines[0], "result"), "pass");
    let lines = results("harness-memory-limit", LIST, &["--max-mib", "64"]);
    let reason = "was killed, as macOS does if a test takes more than 64 MiB";
    assert_eq!(field(&lines[0], "reason"), reason);
    assert_eq!(field(&lines[1], "result"), "pass");
}

/// macOS writes a crash report for each process that a signal ends. So usually none does.
#[test]
fn a_panic_ends_a_test_by_its_signal_only_if_that_is_asked_for() {
    let fake = program(
        "harness-signals",
        "9 app::is_ended_quietly\n3 app::panics panics 37\n",
    );
    let output = test(&fake, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text_of(&output));
    let output = test(&fake, &["--signals", "--filter", "quietly"]);
    let expected = "FAILED  app::is_ended_quietly: returned an error\n\n";
    assert_eq!(text_of(&output), expected);
}

#[test]
fn a_program_that_is_already_there_runs_a_test_that_writes_without_end() {
    let fake = program("harness-size", "1 app::returns\n11 app::writes\n");
    // This only makes the program.
    assert!(test(&fake, &["--filter", "returns"]).status.success());
    let runner = Runner {
        programs: &[fake.folder.join("program/build/dev/app-tests")],
        seconds: 60,
        most_memory: 256,
        most_written: 1 << 20,
        has_signals: false,
        folder: &folder("harness-size-scratch"),
    };
    let tests = read_list("1 app::returns\n11 app::writes\n").unwrap();
    let mut told = Vec::new();
    let give = |test: &vrc::testing::Test, outcome: Option<&vrc::testing::Outcome>| {
        told.push((test.id.clone(), outcome.unwrap().clone()));
    };
    runner
        .run(&tests, std::num::NonZeroUsize::MIN, give)
        .unwrap();
    assert_eq!(told[0].1.problem, None);
    assert_eq!(told[1].1.problem.as_deref(), Some("wrote more than it may"));
    let shown = &told[1].1.output;
    assert!(shown.starts_with("(without the first "), "{}", &shown[..80]);
    assert!(
        shown.len() < 1 << 17,
        "only the end is kept, not {} bytes",
        shown.len()
    );
}

#[test]
fn the_steps_that_tests_need() {
    let fake = program("harness-steps", "1 app::returns\n");
    assert!(test(&fake, &[]).status.success());
    let steps = [
        "bodies app",
        "bodies app_io_tests",
        "bodies app_tests",
        "bodies low",
        "interface app",
        "interface low",
        "test-list app",
    ];
    // Nothing of the crate `above`, which the tests of `app` don't need
    assert_eq!(fake.started(), steps);
    let has = |step: &str, own: &str, word: &str| {
        let words = fake.words(step, own);
        words.split(' ').any(|it| it.ends_with(word))
    };
    for step in ["interface", "bodies", "test-list"] {
        assert!(has(step, "app", "--tests"), "{step}");
    }
    assert!(!has("bodies", "low", "--tests"));
    for (own, root) in [("app_tests", "plain.rt"), ("app_io_tests", "with_io.rt")] {
        let words = [
            "/app.rti",
            "/app.rtc",
            "/std.interface",
            "/core.interface",
            root,
        ];
        assert!(words.iter().all(|word| has("bodies", own, word)), "{own}");
        assert!(!has("bodies", own, "--tests"));
    }
    assert!(!has("bodies", "app_tests", "--if-io-tests"));
    let words = fake.words("bodies", "app_io_tests");
    let (_, after) = words.split_once(" --if-io-tests ").unwrap();
    assert!(after.split(' ').next().unwrap().ends_with("/app.rti"));

    fake.forget();
    assert!(test(&fake, &[]).status.success());
    assert!(fake.started().is_empty(), "all is in the store");
    // A crate is another one with its tests.
    fake.forget();
    fake.write_manifest(
        "app",
        &[
            crate_value("low", &["core"], &[]),
            crate_value("app", &["core", "low"], &[]),
        ],
    );
    fake.vrc(&["check"]);
    assert_eq!(fake.started(), ["bodies app", "interface app"]);
}

#[test]
fn a_crate_with_no_io_test_gets_one_program() {
    let fake = program("harness-one", "1 app::returns\n");
    fs::remove_file(fake.folder.join("toolchain/harness/app_io_tests.bodies")).unwrap();
    let output = test(&fake, &["--release"]);
    assert_eq!(
        text_of(&output),
        "ok      app::returns\n",
        "{}",
        errors_of(&output)
    );
    let programs = fake.folder.join("program/build/release");
    let expected = [".app-tests.lock", "app-tests"].map(|name| programs.join(name));
    assert_eq!(paths_in(&programs), expected);
}

#[test]
fn a_program_that_does_not_call_tests_is_an_error() {
    let fake = program("harness-broken", "1 app::returns\n");
    let mut own = Crate::new("app_tests");
    own.function(
        "main",
        Builder::new(&[], ty::u8()).give(constant(ty::u8(), 7)),
    );
    let file = fake.folder.join("toolchain/harness/app_tests.bodies");
    write(&file, own.file());
    let output = test(&fake, &[]);
    assert_eq!(output.status.code(), Some(1));
    let said = errors_of(&output);
    assert!(said.contains("app-tests doesn't run (Status(7))"), "{said}");
    assert_eq!(text_of(&output), "");
}

#[test]
fn what_is_wrong_with_the_crate_is_told_once() {
    let fake = program("harness-wrong", "1 app::returns\n");
    let refuse = |step: &str, why: &str| {
        let commands = format!("echo 'error: {why}' >&2; exit 1\n");
        fake.before("app", step, &commands);
    };
    refuse("test-list", "only this step finds it");
    let messages = || {
        let output = test(&fake, &["--json"]);
        assert_eq!(output.status.code(), Some(1));
        let lines = json_of(&output);
        let told = lines.iter().map(|line| field(line, "message").to_string());
        told.collect::<Vec<_>>()
    };
    assert_eq!(messages(), ["only this step finds it"]);
    refuse("bodies", "all that is wrong");
    assert_eq!(messages(), ["all that is wrong"]);
}

#[test]
fn a_crate_may_have_the_name_that_a_harness_would_get() {
    let fake = program("harness-names", "1 app::returns\n");
    let crates = [
        crate_value("app_tests", &["core"], &[]),
        crate_value("app", &["core", "app_tests"], &[]),
    ];
    fake.write_manifest("app", &crates);
    fake.write_source("app_tests", "pub fn app_tests();\nstruct app_tests;\n");
    let bodies = Crate::new("app_tests").file();
    write(&fake.sources("app_tests").join("app_tests.bodies"), bodies);
    let harness = fake.folder.join("toolchain/harness/app_tests_.bodies");
    write(&harness, calls("app_tests_", false));
    let output = test(&fake, &[]);
    assert_eq!(
        text_of(&output),
        "ok      app::returns\n",
        "{}",
        errors_of(&output)
    );
}

#[test]
fn what_nobody_can_test_is_refused() {
    let fake = program("harness-refused", LIST);
    let cases: [(&str, &[&str], i32, &str); 6] = [
        (
            "app",
            &["--filter", "_7"],
            0,
            "vrc: 1 passed, 0 failed, 0 ignored",
        ),
        (
            "app",
            &["--filter", "gone"],
            1,
            "no test of `app` has `gone` in its name",
        ),
        ("nothing", &[], 1, "the manifest has no crate `nothing`"),
        (
            "--json",
            &[],
            2,
            "vrc test: the name of a crate has to come first",
        ),
        (
            "app",
            &["--seconds", "0"],
            2,
            "`--seconds` needs a number that isn't 0, not `0`",
        ),
        (
            "app",
            &["--out", "a"],
            2,
            "vrc test: there is no option `--out`",
        ),
    ];
    for (name, options, code, expected) in cases {
        let output = test_of(&fake, name, options);
        let said = errors_of(&output);
        assert_eq!(output.status.code(), Some(code), "{said}");
        assert!(said.contains(expected), "{said}");
    }
}

#[test]
fn a_list_that_is_none_is_refused() {
    let whole = read_list("1 a::b panics 6f0A\n2 a::c ignored\n3 a::d\n").unwrap();
    let expected: Vec<Expected> = whole.into_iter().map(|test| test.expected).collect();
    assert_eq!(
        expected,
        [
            Expected::Panic(b"o\n".into()),
            Expected::Ignored,
            Expected::Return
        ]
    );
    for line in [
        "1",
        "1 a::b ",
        "1 a::b panics",
        "1 a::b panics 6",
        "1 a::b panics 6g",
        "1 a::b later",
        "1 a::b ignored 6f",
    ] {
        let error = read_list(line).unwrap_err();
        assert_eq!(error, format!("`{line}` is no line of a list of tests"));
    }
}

/// The cases follow what `has_message` in the official `bazel/run_tests.sh` does.
#[test]
fn the_message_of_a_panic_is_what_follows_the_last_one() {
    const PANICKED: Ending = Ending::Status(132);
    let has = |errors: &str, text: &str| {
        let expected = Expected::Panic(text.as_bytes().to_vec());
        problem_of(&expected, PANICKED, errors.as_bytes()).is_none()
    };
    for (errors, text) in [
        ("panicked at a.rs:1:2:\nboom\n", "boom"),
        ("panicked: boom\n", "boom"),
        ("panicked: ", ""),
        ("", ""),
        ("before\npanicked at a.rs:1:2:\ntwo\nlines\n", "two\nlines"),
        // The last one that starts a line
        ("panicked: one\npanicked: two\n", "two"),
        ("panicked: one\nit panicked: two\n", "one"),
        // None starts a line, so the first one
        ("it panicked: one, and panicked: two\n", "one"),
        ("it panicked: one, and panicked: two\n", "two"),
        ("panicked at a: b:\nboom", "boom"),
        ("panicked at :\nboom", "boom"),
        // What only looks like the start of one
        ("panicked at a.rs\npanicked: boom", "boom"),
        ("panicked: boom\npanicked at last", "boom\npanicked at last"),
    ] {
        assert!(has(errors, text), "{errors:?} has {text:?}");
    }
    for (errors, text) in [
        ("", "boom"),
        ("boom\n", "boom"),
        ("panicked: one\npanicked: two\n", "one"),
        ("panicked at boom.rs:1:2:\nother\n", "boom"),
        ("panicked: boom\n", "boom\n"),
        ("panicked at a.rs:1:2:\n", "a.rs"),
        ("panicked at a.rs:1:2\nboom\n", "boom"),
        ("panicked, boom\n", "boom"),
        ("two\npanicked: one\n", "two"),
    ] {
        assert!(!has(errors, text), "{errors:?} doesn't have {text:?}");
    }
}
