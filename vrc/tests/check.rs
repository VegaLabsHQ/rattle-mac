//! `vrc check` with a compiler that is a shell script: which steps it runs, in which order and with which words, when it takes
//! their outputs from the store, and what it says when something is wrong.

mod support;

use std::fs;
use std::os::unix::fs::MetadataExt;
use support::{Fake, crate_value, errors_of, folder, json_of, object, paths_in, write};
use vrc::json::Value;

fn text(text: &str) -> Value {
    Value::Text(text.to_string())
}

/// Three crates, each of which uses the one before it, and one that uses none.
fn chain(name: &str) -> Fake {
    Fake::new(
        name,
        &[
            ("low", &["core"]),
            ("middle", &["core", "low"]),
            ("alone", &["core"]),
            ("app", &["std", "middle"]),
        ],
    )
}

#[test]
fn each_step_gets_the_options_of_its_crate_and_what_it_depends_on() {
    let fake = chain("check-words");
    let more = [
        ("edition", Value::Number(2021.0)),
        ("features", Value::List(vec![text("on"), text("more")])),
        ("env", object(vec![("KEY", text("a b=c"))])),
        ("debugAssertions", Value::Bool(false)),
    ];
    let crates = [
        crate_value("low", &["core"], &[]),
        crate_value("app", &["std", "low"], &more),
    ];
    fake.write_manifest("app", &crates);
    let steps = ["interface low", "interface app", "bodies low", "bodies app"];
    let log = fake.logged(&["check", "--jobs", "1"]);
    assert_eq!(log.len(), 2 * steps.len());
    assert!(
        steps
            .iter()
            .all(|step| log.contains(&format!("end {step}"))),
        "{log:?}"
    );

    // The folder of the run has another name each time.
    let running = fake.store().join("running").display().to_string();
    let own = |path: &str| match path.strip_prefix(&running) {
        Some(rest) => rest.split_once("/crates/").unwrap().1.to_string(),
        None => path.to_string(),
    };
    let words = |step: &str| {
        let (step, name) = step.split_once(' ').unwrap();
        fake.words(step, name)
            .split(' ')
            .map(own)
            .collect::<Vec<String>>()
            .join(" ")
    };
    let library = fake.folder.join("toolchain/library").display().to_string();
    let first = "--threads 1 --library-crates core,os,access,heap,global,alloc,std --crate-name";
    let target = "--cfg-target aarch64-macos";
    let of_app = "--edition app/2021 --feature app/on --feature app/more --env app/KEY=a b=c --no-debug-assertions app";
    let core = format!(
        "--interface {library}/core.interface --codegen-interface {library}/core.codegen-interface"
    );
    let std = core.replace("/core.", "/std.");
    let low = "--interface low.rti --codegen-interface low.rtc";
    let expected = [
        format!(
            "interface {first} low --output low.rti --codegen-output low.rtc {target} --edition low/2024 {core} low/src/low.rs"
        ),
        format!(
            "interface {first} app --output app.rti --codegen-output app.rtc {target} {of_app} {std} {low} app/src/app.rs"
        ),
        format!(
            "bodies {first} low --output low.bodies --references-output low.references {target} --edition low/2024 {core} low/src/low.rs"
        ),
        format!(
            "bodies {first} app --output app.bodies --references-output app.references {target} {of_app} {std} {low} app/src/app.rs"
        ),
    ];
    assert_eq!(steps.map(words), expected);
}

#[test]
fn a_crate_waits_only_for_the_interfaces_of_those_that_it_uses() {
    let fake = chain("check-order");
    // Nothing of `low` but its interface is there when `middle` starts, and `app` starts while the MIR of both is made.
    let waits = "while ! grep -q '^end interface app' \"$folder/log\"; do sleep 0.01; done\n";
    fake.before("low", "bodies", waits);
    fake.before("middle", "bodies", waits);
    let log = fake.logged(&["check", "--jobs", "4"]);
    let at = |line: String| log.iter().position(|own| *own == line).unwrap();
    let started = |name: &str| at(format!("start interface {name}"));
    let ended = |name: &str| at(format!("end interface {name}"));
    assert!(
        ended("low") < started("middle") && ended("middle") < started("app"),
        "{log:#?}"
    );
    assert!(ended("app") < at("end bodies low".into()), "{log:#?}");
}

#[test]
fn an_edit_compiles_again_only_what_it_can_change() {
    let fake = chain("check-edits");
    let all = ["alone", "app", "low", "middle"];
    let both = |names: &[&str]| -> Vec<String> {
        let steps = ["bodies", "interface"];
        steps
            .iter()
            .flat_map(|step| names.iter().map(move |name| format!("{step} {name}")))
            .collect()
    };
    assert_eq!(fake.steps(&["check"]), both(&all));
    assert_eq!(fake.steps(&["check"]), both(&[]));
    let source = |lines: &str| fake.write_source("low", lines);
    // Inside a function
    source("pub fn low();\nstruct low;\nfn body() { edited }\n");
    assert_eq!(fake.steps(&["check"]), both(&["low"]));
    // The type of a function. The interface of `middle` stays the same, so `app` isn't compiled again.
    source("pub fn low(u8);\nstruct low;\nfn body() { edited }\n");
    assert_eq!(fake.steps(&["check"]), both(&["low", "middle"]));
    // Only a layout
    source("pub fn low(u8);\nstruct low(u8);\nfn body() { edited }\n");
    assert_eq!(fake.steps(&["check"]), both(&["low", "middle"]));
    // What was there before is still in the store.
    source("pub fn low();\nstruct low;\nfn body() { edited }\n");
    assert_eq!(fake.steps(&["check"]), both(&[]));
}

#[test]
fn whatever_decides_an_output_is_in_its_key() {
    let fake = Fake::new("check-keys", &[("app", &["core"])]);
    let with = |field: &'static str, value: Value| {
        fake.write_manifest("app", &[crate_value("app", &["core"], &[(field, value)])]);
    };
    let library = |file: &str| fake.folder.join("toolchain/library").join(file);
    let both = ["bodies app", "interface app"];
    assert_eq!(fake.steps(&["check"]), both);
    let changes: [(&str, &dyn Fn()); 11] = [
        ("the edition", &|| with("edition", Value::Number(2018.0))),
        ("a feature", &|| {
            with("features", Value::List(vec![text("on")]))
        }),
        ("a variable", &|| {
            with("env", object(vec![("KEY", text("value"))]))
        }),
        ("debug assertions", &|| {
            with("debugAssertions", Value::Bool(false))
        }),
        ("the crates that it uses", &|| {
            fake.write_manifest("app", &[crate_value("app", &["core", "std"], &[])]);
        }),
        ("the path of the root", &|| {
            fs::copy(
                fake.sources("app").join("app.rs"),
                fake.sources("app").join("other.rs"),
            )
            .unwrap();
            with("root", text("app/src/other.rs"));
        }),
        ("another file of the crate", &|| {
            write(&fake.sources("app").join("deep/er/module.rs"), "one")
        }),
        ("its name", &|| {
            fs::rename(
                fake.sources("app").join("deep"),
                fake.sources("app").join("deeper"),
            )
            .unwrap();
        }),
        ("an interface of the library", &|| {
            write(&library("core.interface"), "another")
        }),
        ("the layouts of the library", &|| {
            write(&library("core.codegen-interface"), "another")
        }),
        ("the compiler", &|| {
            let compiler = fake.folder.join("toolchain/bin/rattle");
            let script = fs::read_to_string(&compiler).unwrap();
            fs::write(&compiler, format!("{script}# another\n")).unwrap();
        }),
    ];
    for (what, change) in changes {
        change();
        assert_eq!(fake.steps(&["check"]), both, "{what}");
        assert!(fake.steps(&["check"]).is_empty(), "{what}");
    }
}

#[test]
fn what_decides_no_output_is_in_no_key() {
    let first = chain("check-same");
    assert_eq!(first.steps(&["check", "--jobs", "1"]).len(), 8);
    assert!(first.steps(&["check", "--jobs", "4"]).is_empty());
    // Written again with the same bytes
    let source = first.sources("low").join("low.rs");
    fs::write(&source, fs::read(&source).unwrap()).unwrap();
    assert!(first.steps(&["check"]).is_empty());
    // The same sources and the same compiler in another folder, with the same store
    let second = chain("check-same-elsewhere");
    let store = first.store().display().to_string();
    second.forget();
    let mut command = std::process::Command::new(second.folder.join("toolchain/bin/vrc"));
    command
        .args(["check", "--store", &store, "--manifest"])
        .arg(second.manifest());
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", errors_of(&output));
    assert!(second.log().is_empty(), "{:?}", second.log());
}

const REPORT: &str = "\
error: expected `i32`, found `&str`
 --> low/src/low.rs:3:21
  |
3 | fn wrong() -> i32 { \"text\" }
  |                     ^^^^^^

found 1 error
";

fn refuses(fake: &Fake, name: &str, step: &str, report: &str) {
    fake.before(
        name,
        step,
        &format!("cat >&2 <<'END'\n{report}END\nexit 1\n"),
    );
}

#[test]
fn all_that_is_wrong_is_told_once_and_other_crates_are_still_checked() {
    let fake = chain("check-wrong");
    // Both steps find the same in one crate. In the other, only the second step finds something.
    refuses(&fake, "low", "interface", REPORT);
    refuses(&fake, "low", "bodies", REPORT);
    refuses(&fake, "alone", "bodies", &REPORT.replace("low", "alone"));
    let output = fake.vrc(&["check"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        errors_of(&output),
        format!("{REPORT}\n{}\n", REPORT.replace("low", "alone"))
    );
    assert!(output.stdout.is_empty());
    let started = fake.started();
    assert_eq!(
        started.len(),
        4,
        "`middle` and `app` need `low`: {started:?}"
    );

    let output = fake.vrc(&["check", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let line = |name: &str| {
        object(vec![
            ("file", text(&format!("{name}/src/{name}.rs"))),
            ("line", Value::Number(3.0)),
            ("column", Value::Number(21.0)),
            ("message", text("expected `i32`, found `&str`")),
            ("crate", text(name)),
        ])
    };
    assert_eq!(json_of(&output), [line("low"), line("alone")]);

    // Nothing of a refused step was stored.
    for name in ["low", "alone"] {
        for step in ["interface", "bodies"] {
            let _ = fs::remove_file(fake.sources(name).join(format!("{step}.sh")));
        }
    }
    assert_eq!(fake.steps(&["check"]).len(), 8);
}

#[test]
fn the_errors_that_the_compiler_only_counts_are_told_last() {
    let fake = Fake::new("check-many", &[("app", &["core"])]);
    let errors: String = (1..=100)
        .map(|line| format!("error: wrong\n --> app/src/app.rs:{line}:1\n\n"))
        .collect();
    refuses(
        &fake,
        "app",
        "bodies",
        &format!("{errors}found 130 errors\n"),
    );
    let lines = json_of(&fake.vrc(&["check", "--json"]));
    assert_eq!(lines.len(), 101);
    let last = object(vec![
        ("crate", text("app")),
        ("notShown", Value::Number(30.0)),
    ]);
    assert_eq!(lines[100], last);
}

#[test]
fn a_compiler_that_fails_by_itself_is_told_from_a_wrong_crate() {
    let fake = Fake::new("check-crash", &[("app", &["core"])]);
    fake.before(
        "app",
        "bodies",
        "echo 'what it was about' >&2\nkill -SEGV $$\n",
    );
    let output = fake.vrc(&["check"]);
    assert_eq!(output.status.code(), Some(1));
    let said = errors_of(&output);
    assert!(
        said.starts_with("error: the compiler itself failed on this crate (signal: 11"),
        "{said}"
    );
    assert!(said.contains("what it was about"), "{said}");
    fake.before("app", "bodies", "exit 1\n");
    let said = errors_of(&fake.vrc(&["check"]));
    assert!(
        said.contains("failed on this crate (exit status: 1)"),
        "{said}"
    );
}

#[test]
fn outputs_of_sources_that_change_meanwhile_are_not_used() {
    let fake = chain("check-changing");
    let source = fake.sources("low").join("low.rs");
    // While the first step for `low` runs, someone edits its source and puts the old text back. The compiler may have read
    // either, so all is compiled once more.
    let once = "if [ ! -f \"$folder/done\" ]; then touch \"$folder/done\"; cp \"$root\" \"$folder/old\"; echo edited >> \"$root\"; \
                cp \"$folder/old\" \"$root\"; fi\n";
    fake.before("low", "interface", once);
    let steps = fake.steps(&["check"]);
    assert_eq!(
        steps.iter().filter(|step| *step == "interface low").count(),
        2,
        "{steps:?}"
    );
    assert!(fake.steps(&["check"]).is_empty());
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "pub fn low();\nstruct low;\nfn body() {}\n"
    );

    // Someone who doesn't stop
    fake.before("low", "interface", "echo '// more' >> \"$root\"\n");
    let output = fake.vrc(&["check"]);
    assert_eq!(output.status.code(), Some(1));
    let said = errors_of(&output);
    assert_eq!(
        said,
        "error: its files changed each of the 3 times that it was compiled\n\n"
    );
    let own = json_of(&fake.vrc(&["check", "--json"]));
    assert!(
        own[0].to_string().ends_with(r#""crate":"low"}"#),
        "{}",
        own[0]
    );
}

#[test]
fn errors_in_sources_that_have_changed_since_are_not_told() {
    let fake = Fake::new("check-old-errors", &[("app", &["core"])]);
    // The compiler finds something wrong, but someone puts that right before it says so.
    let once = "if [ ! -f \"$folder/done\" ]; then touch \"$folder/done\"; echo '// right' >> \"$root\"; \
                echo 'error: wrong' >&2; exit 1; fi\n";
    fake.before("app", "bodies", once);
    // One after the other, so that the step before this one can't have noticed.
    let steps = fake.steps(&["check", "--jobs", "1"]);
    assert_eq!(
        steps.iter().filter(|step| *step == "bodies app").count(),
        2,
        "{steps:?}"
    );
}

#[test]
fn outputs_of_a_toolchain_that_changes_meanwhile_are_not_stored() {
    let fake = Fake::new("check-toolchain", &[("app", &["core"])]);
    for file in [
        "library/core.interface",
        "library/std.codegen-interface",
        "bin/rattle",
    ] {
        fake.before(
            "app",
            "bodies",
            &format!("echo '# more' >> \"$folder/{file}\"\n"),
        );
        let output = fake.vrc(&["check"]);
        assert_eq!(output.status.code(), Some(1));
        let expected =
            "error: crate `app`: the toolchain changed while it was used. Run this again\n\n";
        assert_eq!(errors_of(&output), expected, "{file}");
        assert!(paths_in(&fake.store().join("bodies")).is_empty(), "{file}");
    }
}

#[test]
fn a_file_that_is_added_meanwhile_counts_as_a_change() {
    let fake = Fake::new("check-added", &[("app", &["core"])]);
    let add =
        "if [ ! -f \"$folder/done\" ]; then touch \"$folder/done\" \"$beside/module.rs\"; fi\n";
    fake.before("app", "bodies", add);
    let steps = fake.steps(&["check"]);
    assert_eq!(
        steps.iter().filter(|step| *step == "bodies app").count(),
        2,
        "{steps:?}"
    );
}

#[test]
fn a_warning_is_seen_each_time() {
    let fake = Fake::new("check-warning", &[("app", &["core"])]);
    fake.before("app", "bodies", "echo 'note: slow' >&2\n");
    for _ in 0..2 {
        let said = errors_of(&fake.vrc(&["check"]));
        assert!(said.starts_with("note: slow\n"), "{said}");
    }
}

#[test]
fn an_entry_that_is_damaged_or_gone_is_made_again() {
    let fake = chain("check-damaged");
    assert_eq!(fake.steps(&["check"]).len(), 8);
    let entries = fake.entries();
    assert_eq!(entries.len(), 8);
    for entry in &entries {
        let file = paths_in(entry).pop().unwrap();
        let whole = fs::read(&file).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o444);
        // As after the computer has crashed: a file with no bytes
        fs::remove_file(&file).unwrap();
        fs::write(&file, "").unwrap();
        assert_eq!(fake.steps(&["check"]).len(), 1, "{}", entry.display());
        assert_eq!(fs::read(&file).unwrap(), whole);
        // Without one of its files, and without all
        fs::remove_file(&file).unwrap();
        assert_eq!(fake.steps(&["check"]).len(), 1, "{}", entry.display());
        fs::remove_dir_all(entry).unwrap();
        assert_eq!(fake.steps(&["check"]).len(), 1, "{}", entry.display());
        assert!(fake.steps(&["check"]).is_empty());
    }
    assert_eq!(
        paths_in(&fake.store().join("running")),
        [fake.store().join("running/gate")]
    );
}

#[test]
fn sources_may_be_links_and_need_no_folder_of_their_own() {
    let fake = Fake::new("check-links", &[("app", &["core"])]);
    let (program, elsewhere) = (fake.folder.join("program"), folder("check-links-elsewhere"));
    write(&elsewhere.join("module.rs"), "one");
    std::os::unix::fs::symlink(&elsewhere, program.join("linked")).unwrap();
    // This one leads back to where it is, and the other one nowhere.
    std::os::unix::fs::symlink(&program, program.join("around")).unwrap();
    std::os::unix::fs::symlink("absent", program.join("nowhere")).unwrap();
    write(&program.join("main.rs"), "pub fn main();\nstruct Main;\n");
    fake.write_manifest(
        "app",
        &[crate_value("app", &["core"], &[("root", text("main.rs"))])],
    );
    assert_eq!(fake.steps(&["check"]).len(), 2);
    assert!(fake.steps(&["check"]).is_empty());
    write(&elsewhere.join("module.rs"), "two");
    assert_eq!(fake.steps(&["check"]).len(), 2);
}

#[test]
fn a_crate_without_sources_is_named() {
    let fake = chain("check-absent");
    fs::remove_dir_all(fake.sources("low")).unwrap();
    let [line] = json_of(&fake.vrc(&["check", "--json"])).try_into().unwrap();
    let line = line.to_string();
    assert!(
        line.contains("low/src: No such file or directory") && line.ends_with(r#""crate":"low"}"#),
        "{line}"
    );
}

#[test]
fn a_command_line_that_makes_no_sense_is_refused() {
    let fake = Fake::new("check-refused", &[("app", &["core"])]);
    let cases: [(&[&str], &str); 7] = [
        (
            &["check", "--release"],
            "vrc check: there is no option `--release`\n",
        ),
        (&["check", "app"], "vrc check: there is no option `app`\n"),
        (
            &["check", "--json", "--json"],
            "vrc check: `--json` is given twice\n",
        ),
        (&["check", "--jobs"], "vrc check: `--jobs` needs a value\n"),
        (
            &["check", "--jobs", "0"],
            "vrc check: `--jobs` needs a number that isn't 0, not `0`\n",
        ),
        (
            &["check", "--", "word"],
            "vrc check: there is no option `--`\n",
        ),
        (
            &["run", "--store", "x"],
            "vrc run: `--store` is given twice\n",
        ),
    ];
    for (words, expected) in cases {
        let output = fake.vrc(words);
        assert_eq!(output.status.code(), Some(2), "{words:?}");
        assert_eq!(errors_of(&output), expected);
    }
}

#[test]
fn a_manifest_that_is_wrong_is_an_error_for_either_reader() {
    let fake = Fake::new("check-manifest", &[("app", &["core"])]);
    write(&fake.manifest(), "{}");
    let problem = format!(
        "{}: the manifest: the field `format` is missing",
        fake.manifest().display()
    );
    let output = fake.vrc(&["check"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(errors_of(&output), format!("error: {problem}\n\n"));
    let expected = object(vec![
        ("file", Value::Null),
        ("line", Value::Null),
        ("column", Value::Null),
        ("message", text(&problem)),
        ("crate", Value::Null),
    ]);
    assert_eq!(json_of(&fake.vrc(&["check", "--json"])), [expected]);
}
