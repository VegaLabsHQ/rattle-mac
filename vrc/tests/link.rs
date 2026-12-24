//! What `vrc build` links to a program: C, C++ and Objective-C files, static libraries and frameworks, and the app that it makes of
//! it. The compiler is a shell script, and gives MIR that was written by hand.

mod support;

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use support::bodies::Crate;
use support::build::Builder;
use support::encode::{WRAPPING, binary, constant, function, rvalue, ty};
use support::{
    Fake, crate_value, errors_of, folder, json_of, linked_manifest, object, paths_in, write,
};
use vrc::json::{Value, parse};
use vrc::pins::apple_tools;

/// The MIR of a program that calls these functions of C, which take nothing, and ends with the sum of what they give.
fn app(functions: &[&str]) -> Vec<u8> {
    let mut own = Crate::new("app");
    let imports: Vec<u64> = functions
        .iter()
        .map(|name| own.import(name, &[], ty::u8()))
        .collect();
    let mut it = Builder::new(&[], ty::u8());
    let mut sum = constant(ty::u8(), 0);
    for import in imports {
        let value = it.call(ty::u8(), function(import, &[]), &[]);
        let next = rvalue::binary(binary::add(WRAPPING), ty::u8(), sum, value);
        sum = it.set(ty::u8(), next);
    }
    own.function("main", it.give(sum));
    own.file()
}

fn text(text: &str) -> Value {
    Value::Text(text.to_string())
}

fn texts(all: &[&str]) -> Value {
    Value::List(all.iter().map(|it| text(it)).collect())
}

/// The value of `link` in a manifest, with these fields and nothing for the others.
fn link(fields: &[(&str, Value)]) -> Value {
    let mut link = vec![
        ("c", texts(&[])),
        ("frameworks", texts(&[])),
        ("archives", texts(&[])),
        ("bundle", Value::Null),
    ];
    for (name, value) in fields {
        let own = link.iter_mut().find(|(own, _)| own == name);
        own.unwrap().1 = value.clone();
    }
    object(link)
}

/// Makes a program that calls these functions, with these files beside its manifest.
fn program(name: &str, functions: &[&str], own: Value, files: &[(&str, &str)]) -> Fake {
    let fake = Fake::new(name, &[("app", &["core"])]);
    fake.compile_runtime("start.c");
    write(&fake.sources("app").join("app.bodies"), app(functions));
    set_link(&fake, own);
    for (path, text) in files {
        write(&beside(&fake, path), text);
    }
    fake
}

fn set_link(fake: &Fake, link: Value) {
    let crates = [crate_value("app", &["core"], &[])];
    write(&fake.manifest(), linked_manifest("app", &crates, link));
}

fn beside(fake: &Fake, path: &str) -> PathBuf {
    fake.folder.join("program").join(path)
}

/// Runs the program, which has to end with this.
fn expect(fake: &Fake, options: &[&str], code: i32) -> Output {
    let output = fake.vrc(&[&["run"], options].concat());
    assert_eq!(output.status.code(), Some(code), "{}", errors_of(&output));
    output
}

/// How many objects the store has.
fn objects(fake: &Fake) -> usize {
    paths_in(&fake.store().join("objects")).len()
}

/// A static library that is made of this C++ file, with debug information.
fn archive(name: &str, source: &str) -> Vec<u8> {
    let folder = folder(name);
    let tools = apple_tools(&std::env::var("HOME").unwrap()).unwrap();
    write(&folder.join("part.cpp"), source);
    let mut clang = Command::new(&tools.clang);
    clang.arg("-isysroot").arg(&tools.sdk);
    clang.args(["-mmacosx-version-min=14.4", "-g", "-c", "part.cpp"]);
    support::build_command(clang.current_dir(&folder));
    let mut ar = Command::new(tools.clang.with_file_name("ar"));
    ar.args(["rcs", "libpart.a", "part.o"]);
    support::build_command(ar.current_dir(&folder));
    fs::read(folder.join("libpart.a")).unwrap()
}

/// One file in each language. Each gives a bit, if all is as it should be.
const FILES: [(&str, &str); 5] = [
    ("native/shared.h", "#define ONE 1\n"),
    (
        "native/one.c",
        "#include \"shared.h\"\nunsigned char one(void) { return ONE; }\n",
    ),
    (
        "native/two.cpp",
        "#include <string>\nextern \"C\" unsigned char two() { return std::to_string(12).size(); }\n",
    ),
    (
        "native/four.m",
        "#import <Foundation/Foundation.h>\nunsigned char four(void) { return [@\"four\" length]; }\n",
    ),
    (
        "native/eight.mm",
        "#import <Foundation/Foundation.h>\n#include <vector>\n\
         extern \"C\" unsigned char eight() { std::vector<NSString *> all{@\"eigh\", @\"teen\"}; \
         return [all[0] stringByAppendingString:all[1]].length; }\n",
    ),
];

const SOURCES: [&str; 4] = [
    "native/one.c",
    "native/two.cpp",
    "native/four.m",
    "native/eight.mm",
];

#[test]
fn each_language_of_clang_is_compiled_and_linked() {
    let own = link(&[
        ("c", texts(&SOURCES)),
        ("frameworks", texts(&["Foundation"])),
    ]);
    let functions = ["one", "two", "four", "eight"];
    let fake = program("link-languages", &functions, own, &FILES);
    for options in [&[][..], &["--release"]] {
        expect(&fake, options, 15);
    }
}

#[test]
fn a_function_of_a_framework_and_of_a_library_can_be_called() {
    let own = link(&[
        ("frameworks", texts(&["Foundation"])),
        ("archives", texts(&["lib/libparts.a"])),
    ]);
    // `NSRealMemoryAvailable` is there only for the linker to find. Its last bits are 0.
    let functions = ["NSRealMemoryAvailable", "part"];
    let fake = program("link-archive", &functions, own.clone(), &[]);
    let source = "#include <string>\nextern \"C\" unsigned char part() { return std::string(\"parts\").size(); }\n";
    write(
        &beside(&fake, "lib/libparts.a"),
        archive("link-archive-library", source),
    );
    expect(&fake, &[], 5);

    set_link(&fake, link(&[("archives", texts(&["lib/libparts.a"]))]));
    let output = fake.vrc(&["build", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let said = json_of(&output)[0].to_string();
    assert!(
        said.contains("the linker refused `app`") && said.contains("_NSRealMemoryAvailable"),
        "{said}"
    );
    set_link(&fake, link(&[("archives", texts(&["lib/gone.a"]))]));
    let said = errors_of(&fake.vrc(&["build"]));
    assert!(
        said.contains("lib/gone.a: No such file or directory"),
        "{said}"
    );
}

/// Both of these are the same product and sum. Rounded only once, that has another last bit.
/// Each of the two files alone would fit.
#[test]
fn a_program_that_macos_could_not_start_is_refused() {
    let half = |name: &str, size: u32| {
        format!(
            "static char bytes[{size}u << 20];\nunsigned char {name}(void) {{ volatile char *all = bytes; return all[sizeof bytes - 1]; }}\n"
        )
    };
    let c = link(&[("c", texts(&["a.c", "b.c"]))]);
    let files = [("a.c", &*half("a", 1000)), ("b.c", &*half("b", 1000))];
    let fake = program("link-too-large", &["a", "b"], c, &files);
    let output = fake.vrc(&["build"]);
    let errors = errors_of(&output);
    assert_eq!(output.status.code(), Some(1), "{errors}");
    assert!(
        errors.contains("`app` needs 2097") && errors.contains("more than 2080374784"),
        "{errors}"
    );
    write(&beside(&fake, "b.c"), half("b", 900));
    expect(&fake, &[], 0);
}

#[test]
fn a_product_and_a_sum_are_rounded_one_after_the_other() {
    const SOURCE: &str = "\
__attribute__((noinline)) static double add(double a, double b, double c) { return a * b + c; }
unsigned char is_rounded_twice(void) {
    volatile double a = 0x1.0000002p0;
    return add(a, a, -1.0) == 0x1p-26;
}
";
    let own = link(&[("c", texts(&["round.c"]))]);
    let fake = program(
        "link-round",
        &["is_rounded_twice"],
        own,
        &[("round.c", SOURCE)],
    );
    for options in [&[][..], &["--release"]] {
        expect(&fake, options, 1);
    }
}

#[test]
fn an_edit_of_a_header_compiles_only_what_reads_it() {
    let own = link(&[("c", texts(&["native/one.c", "native/two.cpp"]))]);
    let fake = program("link-header", &["one", "two"], own, &FILES);
    expect(&fake, &[], 3);
    let before = objects(&fake);
    expect(&fake, &[], 3);
    assert_eq!(objects(&fake), before);
    write(&beside(&fake, "native/shared.h"), "#define ONE 11\n");
    expect(&fake, &[], 13);
    assert_eq!(objects(&fake), before + 1);
}

#[test]
fn what_clang_says_is_passed_on() {
    let files = [
        ("a.c", "unsigned char one(void) { return missing; }\n"),
        ("b.c", "#include \"gone.h\"\n"),
        (
            "c.c",
            "unsigned char two(void) { int *p = 5; return p != 0; }\n",
        ),
    ];
    let own = |names: &[&str]| link(&[("c", texts(names))]);
    let fake = program("link-errors", &["two"], own(&["a.c", "b.c"]), &files);
    let output = fake.vrc(&["build", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let lines = json_of(&output);
    let expected = [
        (
            "clang refused `a.c` (exit status: 1):",
            "a.c:1:34: error: use of undeclared identifier 'missing'",
        ),
        (
            "clang refused `b.c` (exit status: 1):",
            "b.c:1:10: fatal error: 'gone.h' file not found",
        ),
    ];
    assert_eq!(lines.len(), expected.len());
    for (line, (start, found)) in lines.iter().zip(expected) {
        let Some(Value::Text(message)) = line.get("message") else {
            panic!("{line}");
        };
        assert!(
            message.starts_with(start) && message.contains(found),
            "{message}"
        );
    }

    // A warning comes back with each build, and stops none.
    set_link(&fake, own(&["c.c"]));
    write(
        &beside(&fake, "c.c"),
        "#warning look here\nunsigned char two(void) { return 2; }\n",
    );
    for _ in 0..2 {
        let said = errors_of(&expect(&fake, &[], 2));
        assert!(said.contains("c.c:1:2: warning: look here"), "{said}");
    }
}

#[test]
fn the_same_files_in_another_folder_give_the_same_program() {
    const SOURCE: &str =
        "#include <string.h>\nunsigned char length(void) { return strlen(__FILE__); }\n";
    // Its debug information says where it was compiled, so both programs get the same one.
    let library = archive(
        "link-same-library",
        "extern \"C\" unsigned char part() { return 1; }\n",
    );
    let build = |name: &str, options: &[&str]| {
        let own = link(&[
            ("c", texts(&["native/file.c"])),
            ("archives", texts(&["lib/libpart.a"])),
        ]);
        let files = [("native/file.c", SOURCE)];
        let fake = program(name, &["length", "part"], own, &files);
        write(&beside(&fake, "lib/libpart.a"), &library);
        expect(&fake, options, "native/file.c".len() as i32 + 1);
        let level = if options.is_empty() { "dev" } else { "release" };
        fs::read(beside(&fake, &format!("build/{level}/app"))).unwrap()
    };
    for options in [&[][..], &["--release"]] {
        let [one, other] = ["link-same", "link-same-elsewhere"].map(|name| build(name, options));
        assert!(one == other, "{options:?}");
    }
}

/// A program that tells whether it is in the app that it should be in.
const IN_APP: &str = "\
#import <Foundation/Foundation.h>
unsigned char is_in_app(void) {
    NSBundle *own = NSBundle.mainBundle;
    return [own.bundleIdentifier isEqual:@\"com.example.app\"] && [[own objectForInfoDictionaryKey:@\"Own\"] isEqual:@\"a & <b>\"];
}
";

fn bundled(info: Vec<(&str, Value)>) -> Value {
    let bundle = object(vec![
        ("name", text("An App")),
        ("identifier", text("com.example.app")),
        ("info", object(info)),
    ]);
    link(&[
        ("c", texts(&["in_app.m"])),
        ("frameworks", texts(&["Foundation"])),
        ("bundle", bundle),
    ])
}

fn said_by(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        errors_of(&output)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_app_has_the_program_and_what_describes_it() {
    let info = vec![
        ("Own", text("a & <b>")),
        ("LSUIElement", Value::Bool(true)),
        ("Whole", Value::Number(12.0)),
        ("Part", Value::Number(0.5)),
        (
            "Lists",
            Value::List(vec![
                texts(&["one"]),
                object(vec![("two", Value::Bool(false))]),
            ]),
        ),
    ];
    let fake = program(
        "link-app",
        &["is_in_app"],
        bundled(info.clone()),
        &[("in_app.m", IN_APP)],
    );
    expect(&fake, &[], 1);

    let app = beside(&fake, "build/dev/An App.app");
    let mut plutil = Command::new("/usr/bin/plutil");
    plutil
        .args(["-convert", "json", "-o", "-"])
        .arg(app.join("Contents/Info.plist"));
    let found = parse(&said_by(&mut plutil)).unwrap();
    let own = [
        ("CFBundleExecutable", "app"),
        ("CFBundleIdentifier", "com.example.app"),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", "An App"),
        ("CFBundlePackageType", "APPL"),
        ("LSMinimumSystemVersion", "14.4"),
    ];
    let all: Vec<(&str, Value)> = own
        .iter()
        .map(|(key, value)| (*key, text(value)))
        .chain(info)
        .collect();
    for (key, value) in &all {
        assert_eq!(found.get(key), Some(value), "{key}");
    }
    assert!(
        matches!(&found, Value::Object(fields) if fields.len() == all.len()),
        "{found}"
    );
    said_by(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&app),
    );

    // Nobody has to wait again until macOS has checked the program, unless something in the app has changed.
    let place = |path: &Path| fs::metadata(path).unwrap().ino();
    let before = place(&app);
    expect(&fake, &[], 1);
    assert_eq!(place(&app), before);
    set_link(&fake, bundled(vec![("Own", text("another"))]));
    expect(&fake, &[], 0);
    assert_ne!(place(&app), before);
    let names = [".An App.app.lock", ".app.lock", "An App.app", "app"];
    let left = paths_in(app.parent().unwrap());
    let is_known = |path: &PathBuf| names.iter().any(|name| path.ends_with(name));
    assert!(left.iter().all(is_known), "{left:?}");
}

#[test]
fn an_app_that_cannot_be_made_is_refused_by_the_field() {
    let cases = [
        (
            vec![("CFBundleName", text("b"))],
            "link.bundle.info: `CFBundleName` is made from the rest of the manifest",
        ),
        (
            vec![("Own", object(vec![("deep", Value::Null)]))],
            "link.bundle.info: `Own`: `deep`: a property list has no `null`",
        ),
        (
            vec![("Own", text("\u{7}"))],
            "link.bundle.info: `Own`: a property list can't have the text \"\\u{7}\"",
        ),
    ];
    let fake = program(
        "link-no-app",
        &["is_in_app"],
        bundled(Vec::new()),
        &[("in_app.m", IN_APP)],
    );
    for (info, expected) in cases {
        set_link(&fake, bundled(info));
        let output = fake.vrc(&["build"]);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(errors_of(&output), format!("error: {expected}\n\n"));
    }
    assert!(!beside(&fake, "build/dev/app").exists());
}
