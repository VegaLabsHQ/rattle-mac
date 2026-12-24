//! What `vrc.json` may say, and what is refused. Each refusal has to name the field or the crate.

use std::collections::BTreeMap;
use vrc::json::{Value, parse};
use vrc::manifest::{
    Bundle, Crate, ForeignSource, Language, Link, Manifest, SystemVersion, Target,
};

/// The program comes first here, so the order of a build differs from the order in the file.
const VALID: &str = r#"{"format": 1, "program": "app", "target": "aarch64-macos", "minimumSystem": "14.4",
 "crates": [{"name": "app", "root": "src/main.rs", "dependencies": ["core", "std", "shapes", "math"], "edition": 2024,
             "features": ["on"], "env": {"CARGO_MANIFEST_DIR": "."}, "debugAssertions": true, "library": false},
            {"name": "shapes", "root": "../shapes/src/lib.rt", "dependencies": ["core", "math"], "edition": 2021,
             "features": [], "env": {}, "debugAssertions": false, "library": true},
            {"name": "math", "root": "../math/src/lib.rs", "dependencies": ["core"], "edition": 2024,
             "features": [], "env": {}, "debugAssertions": false, "library": true, "sliced": true, "unproved": ["solve"]}],
 "link": {"c": ["src/echo.c"], "frameworks": ["Metal"], "archives": ["lib/libz.a"], "bundle": null}, "axioms": ["math::*"]}"#;

/// Reads the valid manifest after one change, and gives the error.
fn refusal(from: &str, to: &str) -> String {
    assert_eq!(
        VALID.matches(from).count(),
        1,
        "`{from}` has to be in the manifest once"
    );
    Manifest::parse(&VALID.replace(from, to))
        .expect_err(to)
        .to_string()
}

fn texts(all: &[&str]) -> Vec<String> {
    all.iter().map(ToString::to_string).collect()
}

#[test]
fn a_valid_manifest_gives_every_field_and_the_crates_in_build_order() {
    let manifest = Manifest::parse(VALID).expect("the manifest is valid");
    let names: Vec<&str> = manifest.crates.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["math", "shapes", "app"]);
    assert_eq!(manifest.program, "app");
    assert_eq!(manifest.target, Target::Aarch64Macos);
    assert_eq!(
        manifest.minimum_system,
        SystemVersion {
            major: 14,
            minor: 4
        }
    );
    assert_eq!(manifest.axioms, ["math::*"]);
    let link = Link {
        c: vec![ForeignSource {
            path: "src/echo.c".to_string(),
            language: Language::C,
        }],
        frameworks: texts(&["Metal"]),
        archives: texts(&["lib/libz.a"]),
        bundle: None,
    };
    assert_eq!(manifest.link, link);
    let app = Crate {
        name: "app".to_string(),
        root: "src/main.rs".to_string(),
        dependencies: texts(&["core", "std", "shapes", "math"]),
        edition: 2024,
        features: texts(&["on"]),
        env: BTreeMap::from([("CARGO_MANIFEST_DIR".to_string(), ".".to_string())]),
        debug_assertions: true,
        library: false,
        sliced: false,
        unproved: Vec::new(),
    };
    assert_eq!(manifest.crates[2], app);
    let shapes = Crate {
        name: "shapes".to_string(),
        root: "../shapes/src/lib.rt".to_string(),
        dependencies: texts(&["core", "math"]),
        edition: 2021,
        features: Vec::new(),
        env: BTreeMap::new(),
        debug_assertions: false,
        library: true,
        sliced: false,
        unproved: Vec::new(),
    };
    assert_eq!(manifest.crates[1], shapes);
    assert!(manifest.crates[0].sliced);
    assert_eq!(manifest.crates[0].unproved, ["solve"]);
}

#[test]
fn a_bundle_has_a_name_an_identifier_and_values() {
    let bundle = r#""bundle": {"name": "App", "identifier": "com.example.app", "info": {"LSUIElement": true}}"#;
    let manifest =
        Manifest::parse(&VALID.replace(r#""bundle": null"#, bundle)).expect("the bundle is valid");
    let wanted = Bundle {
        name: "App".to_string(),
        identifier: "com.example.app".to_string(),
        info: vec![("LSUIElement".to_string(), Value::Bool(true))],
    };
    assert_eq!(manifest.link.bundle, Some(wanted));
    let error = refusal(
        r#""bundle": null"#,
        r#""bundle": {"name": "App", "identifier": "com.example.app", "info": {}, "icon": "a"}"#,
    );
    assert_eq!(
        error,
        "link.bundle: there is no field `icon` in this format"
    );
}

#[test]
fn an_app_needs_a_name_for_a_file_and_an_identifier() {
    let refusal_of = |name: &str, identifier: &str| {
        let bundle = format!(
            r#""bundle": {{"name": "{name}", "identifier": "{identifier}", "info": {{}}}}"#
        );
        refusal(r#""bundle": null"#, &bundle)
    };
    for name in ["", ".app", "../App", "a/b", "a:b"] {
        let wanted = "link.bundle.name: expected a name that a file can have";
        assert_eq!(
            refusal_of(name, "com.example.app"),
            format!("{wanted}, and found \"{name}\"")
        );
    }
    for identifier in [
        "",
        "com.example.my app",
        "com.example.my_app",
        "com/example",
    ] {
        let wanted = "link.bundle.identifier: expected an identifier like \"com.example.app\"";
        assert_eq!(
            refusal_of("App", identifier),
            format!("{wanted}, and found \"{identifier}\"")
        );
    }
}

#[test]
fn the_extension_of_a_file_tells_its_language() {
    let languages = [
        ("echo.c", Language::C),
        ("echo.cpp", Language::Cpp),
        ("echo.m", Language::ObjectiveC),
        ("echo.mm", Language::ObjectiveCpp),
    ];
    for (path, language) in languages {
        let manifest = Manifest::parse(&VALID.replace("src/echo.c", path)).expect(path);
        let path = path.to_string();
        assert_eq!(manifest.link.c, [ForeignSource { path, language }]);
    }
    for path in ["echo", "echo.h", "echo.C", "echo.o", ".c"] {
        assert_eq!(
            refusal("src/echo.c", path),
            format!("link.c[0]: `{path}` is no .c, .cpp, .m or .mm file")
        );
    }
}

#[test]
fn a_crate_is_built_with_only_what_it_needs() {
    let manifest = Manifest::parse(VALID).expect("the manifest is valid");
    let names =
        |crates: Vec<Crate>| -> Vec<String> { crates.into_iter().map(|it| it.name).collect() };
    assert_eq!(names(manifest.crates_for("math")), ["math"]);
    assert_eq!(names(manifest.crates_for("shapes")), ["math", "shapes"]);
    assert_eq!(names(manifest.needed_crates()), ["math", "shapes", "app"]);
    assert!(manifest.crates_for("absent").is_empty());
    // The library is no crate of the manifest, so it has no tests here.
    assert!(manifest.crates_for("std").is_empty());
}

#[test]
fn a_field_that_is_not_known_is_refused_at_every_level() {
    assert_eq!(
        refusal(r#""axioms":"#, r#""axiom": 1, "axioms":"#),
        "the manifest: there is no field `axiom` in this format"
    );
    assert_eq!(
        refusal(r#""root": "src/main.rs""#, r#""roots": "src/main.rs""#),
        "crate `app`: there is no field `roots` in this format"
    );
    assert_eq!(
        refusal(r#""c":"#, r#""cpp": [], "c":"#),
        "link: there is no field `cpp` in this format"
    );
}

#[test]
fn a_missing_field_is_refused() {
    assert_eq!(
        refusal(r#", "axioms": ["math::*"]"#, ""),
        "the manifest: the field `axioms` is missing"
    );
    assert_eq!(
        refusal(r#""root": "src/main.rs", "#, ""),
        "crate `app`: the field `root` is missing"
    );
    assert_eq!(
        refusal(r#""frameworks": ["Metal"], "#, ""),
        "link: the field `frameworks` is missing"
    );
}

#[test]
fn a_dependency_that_is_not_there_is_refused() {
    let error = refusal(r#"["core", "math"]"#, r#"["core", "maths"]"#);
    assert_eq!(
        error,
        "crate `shapes`: it depends on `maths`, but no crate has that name"
    );
}

#[test]
fn crates_that_depend_on_each_other_are_refused() {
    let error = refusal(
        r#""dependencies": ["core"]"#,
        r#""dependencies": ["core", "shapes"]"#,
    );
    assert_eq!(
        error,
        "crates: these depend on each other: shapes -> math -> shapes"
    );
    let error = refusal(r#""dependencies": ["core"]"#, r#""dependencies": ["math"]"#);
    assert_eq!(error, "crates: these depend on each other: math -> math");
}

#[test]
fn two_crates_with_one_name_are_refused() {
    assert_eq!(
        refusal(r#""name": "math""#, r#""name": "shapes""#),
        "crates: two crates are named `shapes`"
    );
}

#[test]
fn a_system_older_than_the_runtime_needs_is_refused() {
    for old in ["14.3", "13.9", "9.10"] {
        let error = refusal(
            r#""minimumSystem": "14.4""#,
            &format!(r#""minimumSystem": "{old}""#),
        );
        assert_eq!(
            error,
            format!(r#"minimumSystem: the runtime needs at least "14.4", and found "{old}""#)
        );
    }
    for wrong in [r#""14""#, r#""+14.4""#, r#""14.04""#, r#""14.4.1""#, "14.4"] {
        let error = refusal(
            r#""minimumSystem": "14.4""#,
            &format!(r#""minimumSystem": {wrong}"#),
        );
        assert_eq!(
            error,
            format!(r#"minimumSystem: expected a version like "14.4", and found {wrong}"#)
        );
    }
    for new in ["14.10", "15.0"] {
        Manifest::parse(&VALID.replace("14.4", new)).expect(new);
    }
}

#[test]
fn ios_has_versions_of_its_own() {
    for (name, target) in [
        ("aarch64-ios", Target::Aarch64Ios),
        ("aarch64-ios-simulator", Target::Aarch64IosSimulator),
    ] {
        let with = |version: &str| {
            let text = VALID.replace("aarch64-macos", name);
            Manifest::parse(&text.replace("14.4", version))
        };
        let manifest = with("17.4").expect(name);
        assert_eq!(manifest.target, target);
        assert_eq!(target.name(), name);
        // The compiler knows no iOS yet.
        assert_eq!(target.cfg_name(), "aarch64-macos");
        assert_eq!(
            manifest.check_runs_here(),
            Err(format!(
                "this runs only on `aarch64-macos`, and the target of the manifest is `{name}`"
            ))
        );
        for old in ["17.3", "14.4"] {
            assert_eq!(
                with(old).expect_err(old).to_string(),
                format!(r#"minimumSystem: the runtime needs at least "17.4", and found "{old}""#)
            );
        }
    }
    let here = Manifest::parse(VALID).expect("the manifest is valid");
    assert_eq!(here.check_runs_here(), Ok(()));
}

#[test]
fn the_format_is_checked_before_the_fields() {
    let error = refusal(r#""format": 1, "program""#, r#""format": 2, "app""#);
    assert_eq!(error, "format: this vrc reads only format 1, and found 2");
}

#[test]
fn wrong_values_are_refused_by_place() {
    let cases = [
        (
            r#""program": "app""#,
            r#""program": "game""#,
            "program: no crate is named `game`",
        ),
        (
            r#""target": "aarch64-macos""#,
            r#""target": "x86_64-linux""#,
            r#"target: expected "aarch64-macos" or "aarch64-ios" or "aarch64-ios-simulator", and found "x86_64-linux""#,
        ),
        (
            r#""name": "math""#,
            r#""name": "std""#,
            "crate `std`: the standard library has this name, and is not listed",
        ),
        (
            r#""name": "math""#,
            r#""name": "../math""#,
            r#"crates[2].name: expected the name of a crate, which is an identifier, and found "../math""#,
        ),
        (
            r#""edition": 2021"#,
            r#""edition": 2020"#,
            "crates[1].edition: expected 2015, 2018, 2021 or 2024, and found 2020",
        ),
        (
            r#""root": "src/main.rs""#,
            r#""root": "/src/main.rs""#,
            r#"crates[0].root: expected a path that is relative to the manifest's folder, and found "/src/main.rs""#,
        ),
        (
            r#"["src/echo.c"]"#,
            r#"["/echo.c"]"#,
            r#"link.c[0]: expected a path that is relative to the manifest's folder, and found "/echo.c""#,
        ),
        (
            r#"["on"]"#,
            r#"["on", "on"]"#,
            "crates[0].features: `on` is listed twice",
        ),
        (
            r#"["on"]"#,
            r#"["on", ""]"#,
            r#"crates[0].features[1]: expected a string that isn't empty, and found """#,
        ),
        (
            r#"["on"]"#,
            r#""on""#,
            r#"crates[0].features: expected a list, and found "on""#,
        ),
        (
            r#"{"CARGO_MANIFEST_DIR": "."}"#,
            r#"{"A=B": "."}"#,
            r#"crates[0].env.A=B: this can't be the name of a variable, and found ".""#,
        ),
        (
            r#"{"CARGO_MANIFEST_DIR": "."}"#,
            r#"{"A": 1}"#,
            "crates[0].env.A: expected a string, and found 1",
        ),
        (
            r#""debugAssertions": true"#,
            r#""debugAssertions": 1"#,
            "crates[0].debugAssertions: expected true or false, and found 1",
        ),
        (
            r#""sliced": true"#,
            r#""sliced": null"#,
            "crates[2].sliced: expected true or false, and found null",
        ),
    ];
    for (from, to, wanted) in cases {
        assert_eq!(refusal(from, to), wanted);
    }
    assert_eq!(
        Manifest::parse("[]").expect_err("a list").to_string(),
        "the manifest: expected an object, and found []"
    );
    assert_eq!(
        Manifest::parse("{\n  \"format\" 1}")
            .expect_err("no colon")
            .to_string(),
        "2:12: expected `:` after the name `format`"
    );
}

#[test]
fn an_archive_outside_the_folder_is_refused() {
    let error = refusal(r#"["lib/libz.a"]"#, r#"["/libz.a"]"#);
    let wanted = r#"link.archives[0]: expected a path that is relative to the manifest's folder, and found "/libz.a""#;
    assert_eq!(error, wanted);
}

#[test]
fn a_crate_is_named_by_an_identifier() {
    for name in [
        "", "2d", "a-b", "a b", "\u{AC00}", "_", "crate", "self", "Self", "super", "extern",
    ] {
        let error = refusal(r#""name": "math""#, &format!(r#""name": "{name}""#));
        let wanted = "crates[2].name: expected the name of a crate, which is an identifier";
        assert_eq!(error, format!("{wanted}, and found \"{name}\""));
    }
}

#[test]
fn the_standard_library_is_depended_on_but_not_listed() {
    let names = ["core", "os", "access", "heap", "global", "alloc", "std"];
    let all = format!(r#""dependencies": ["{}"]"#, names.join(r#"", ""#));
    let manifest = Manifest::parse(&VALID.replace(r#""dependencies": ["core"]"#, &all))
        .expect("all seven are known");
    assert_eq!(manifest.crates[0].dependencies, names);
    for name in names {
        let error = refusal(r#""name": "math""#, &format!(r#""name": "{name}""#));
        assert_eq!(
            error,
            format!("crate `{name}`: the standard library has this name, and is not listed")
        );
    }
}

#[test]
fn every_rust_edition_is_read() {
    for year in [2015, 2018, 2021, 2024] {
        let text = VALID.replace(r#""edition": 2021"#, &format!(r#""edition": {year}"#));
        assert_eq!(
            Manifest::parse(&text).expect("a Rust edition").crates[1].edition,
            year
        );
    }
}

#[test]
fn a_file_is_named_in_its_errors() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = folder.join("vrc.json");
    std::fs::write(&file, VALID).expect("the test can write its file");
    assert_eq!(Manifest::read(&file), Manifest::parse(VALID));
    std::fs::write(&file, "{").expect("the test can write its file");
    let error = Manifest::read(&file)
        .expect_err("half an object")
        .to_string();
    assert_eq!(
        error,
        format!("{}: 1:2: expected the name of a field", file.display())
    );
    let absent = folder.join("absent.json");
    let error = Manifest::read(&absent).expect_err("no file").to_string();
    assert!(
        error.starts_with(&format!("{}: ", absent.display())),
        "{error}"
    );
}

#[test]
fn a_long_chain_of_crates_is_ordered_without_deep_recursion() {
    let count = 100_000;
    let chain: Vec<Vec<usize>> = (0..count)
        .map(|node| {
            if node + 1 < count {
                vec![node + 1]
            } else {
                Vec::new()
            }
        })
        .collect();
    let order = vrc::graph::dependencies_first(&chain).expect("a chain has no cycle");
    assert!(order.iter().copied().eq((0..count).rev()));
}

#[test]
fn a_manifest_is_the_same_after_it_was_written() {
    let written = parse(VALID).expect("the manifest is JSON").to_string();
    assert_eq!(Manifest::parse(&written), Manifest::parse(VALID));
}
