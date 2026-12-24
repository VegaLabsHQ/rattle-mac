//! Runs the cases of `support/cases.rs`.
//!
//! They are all in one program, since macOS takes seconds to look at each new executable.

mod support;

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use support::build::crate_with_harness;
use support::cases::{Case, all_cases, deep_frame};

/// The same deep frame, whose function is told not to touch the pages in between.
fn unprobed(folder: &Path) -> std::path::PathBuf {
    let mut own = crate_with_harness("unprobed");
    own.function("main", deep_frame());
    let text = support::text_of(&support::modules(
        "running-unprobed",
        "unprobed",
        &[own.file()],
    ));
    let probes = "\"probe-stack\"=\"inline-asm\" \"stack-probe-size\"=\"16384\"";
    assert!(text.contains(probes), "the attributes have changed");
    let text = text
        .replace(probes, "")
        .replace("@rattle_main", "@unprobed_main")
        .replace("@rattle_method_too_deep", "@unprobed_method_too_deep");
    // The data and the functions were two modules, and declared what the other has.
    let path = folder.join("unprobed.ll");
    std::fs::write(&path, joined(&text)).unwrap();
    path
}

/// Takes out what is a second time in the text of several modules.
fn joined(text: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    let is_head = |line: &str| line.starts_with("target ") || line.starts_with("declare ");
    text.lines()
        .filter(|line| !is_head(line) || seen.insert(line.to_string()))
        .map(|line| format!("{line}\n"))
        .collect()
}

/// Every case at each level, with the line that it gave.
fn results() -> &'static [(&'static str, Case, String)] {
    static RESULTS: OnceLock<Vec<(&str, Case, String)>> = OnceLock::new();
    RESULTS.get_or_init(|| {
        let mut out = Vec::new();
        for level in ["-O1", "-O3"] {
            let mut cases = all_cases();
            let mut modules =
                support::modules(&format!("running{level}"), "cases", &[cases.own.file()]);
            let folder = support::folder(&format!("running{level}-executable"));
            modules.push(unprobed(&folder));
            let executable = folder.join("cases");
            support::link("harness.c", &modules, level, &executable);

            // This one shows that the harness sees a frame that steps over the guard.
            cases.all.push(Case {
                name: "control",
                how: "unprobed",
                expected: "",
            });
            let number = |(number, case): (usize, &Case)| format!("{number}{}", case.how);
            let output = Command::new(&executable)
                .args(cases.all.iter().enumerate().map(number))
                .output();
            let output = output.unwrap();
            let text = String::from_utf8(output.stdout).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(
                lines.len(),
                cases.all.len(),
                "{text}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            out.extend(
                cases
                    .all
                    .into_iter()
                    .zip(lines)
                    .map(|(case, line)| (level, case, line.to_string())),
            );
        }
        out
    })
}

/// Checks the cases whose names start like this.
fn check(prefix: &str) {
    let mut count = 0;
    let mut wrong = String::new();
    for (level, case, line) in results().iter().filter(|it| it.1.name.starts_with(prefix)) {
        count += 1;
        if line != case.expected {
            wrong += &format!(
                "{} at {level}: `{line}`, but `{}` is right\n",
                case.name, case.expected
            );
        }
    }
    assert!(count > 0 && wrong.is_empty(), "{wrong}");
}

#[test]
fn limits_are_those_of_the_semantics() {
    check("limits_");
}

#[test]
fn everything_else_runs() {
    let mut wrong = String::new();
    for (level, case, line) in results() {
        if !case.expected.is_empty() && line != case.expected {
            wrong += &format!(
                "{} at {level}: `{line}`, but `{}` is right\n",
                case.name, case.expected
            );
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn stack_probe() {
    check("stack_probe");
    // Without the probes, the same frame gets past the guard and changes what is there. It ends as if all
    // were well.
    for (level, _, line) in results().iter().filter(|it| it.1.name == "control") {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [reported, changed, "exit", "0"] = words[..] else {
            panic!("{level}: {line}")
        };
        assert_eq!(reported, "7", "{level}: {line}");
        assert!(changed.parse::<usize>().unwrap() > 0, "{level}: {line}");
    }
}
