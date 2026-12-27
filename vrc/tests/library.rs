//! What `vrc build` makes of a crate that has no `main`, for a program that is written in C. The compiler is a shell script, and
//! gives MIR that was written by hand.

mod support;

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::bodies::{Crate, Crossing};
use support::build::Builder;
use support::encode::{WRAPPING, binary, function, rvalue, ty};
use support::{Borrower, Fake, crate_value, errors_of, linked_manifest, object, write};
use vrc::json::Value;
use vrc::manifest::Target;
use vrc::pins::{apple_tools, tools_for};

/// Its C++ and its Objective-C file. The program that uses the library has a function `two` of its own.
const FILES: [(&str, &str); 2] = [
    (
        "native/two.cpp",
        "#include <string>\nextern \"C\" unsigned char two() { return std::to_string(12).size(); }\n",
    ),
    (
        "native/four.m",
        "#import <Foundation/Foundation.h>\nunsigned char four(void) { return [@\"four\" length]; }\n",
    ),
];

/// The MIR of a library that exports the sum of what `two` and `four` give, under each of these names.
fn bodies(names: &[&str]) -> Vec<u8> {
    let mut own = Crate::new("app");
    let [two, four] = ["two", "four"].map(|name| own.import(name, &[], ty::u8()));
    for (number, name) in names.iter().enumerate() {
        let mut it = Builder::new(&[], ty::u8());
        let [two, four] = [two, four].map(|id| it.call(ty::u8(), function(id, &[]), &[]));
        let sum = rvalue::binary(binary::add(WRAPPING), ty::u8(), two, four);
        let sum = it.set(ty::u8(), sum);
        let sum = it.give(sum);
        let path = own.path(&format!("sum{number}"));
        own.record(&path, &Crossing::entry(&path, &sum, Some(name)).record());
        own.function(&format!("sum{number}"), sum);
    }
    own.file()
}

/// Makes a library that exports this, with this in the field `bundle` of its manifest.
fn library(name: &str, exports: &[&str], bundle: Value) -> Fake {
    let fake = Fake::new(name, &[("app", &["core"])]);
    fake.compile_runtime("start.c");
    fake.compile_runtime_as("enter.c", "enter.o");
    write(&fake.sources("app").join("app.bodies"), bodies(exports));
    let texts = |all: &[&str]| {
        let text = |it: &&str| Value::Text(it.to_string());
        Value::List(all.iter().map(text).collect())
    };
    let link = object(vec![
        ("c", texts(&FILES.map(|(path, _)| path))),
        ("frameworks", texts(&["Foundation"])),
        ("archives", texts(&[])),
        ("bundle", bundle),
    ]);
    let crates = [crate_value(
        "app",
        &["core"],
        &[("library", Value::Bool(true))],
    )];
    write(&fake.manifest(), linked_manifest("app", &crates, link));
    for (path, text) in FILES {
        write(&fake.folder.join("program").join(path), text);
    }
    fake
}

fn build(fake: &Fake, options: &[&str]) {
    let output = fake.vrc(&[&["build"], options].concat());
    assert!(output.status.success(), "{}", errors_of(&output));
}

/// Links a C program with an archive and nothing else, runs it, and gives its exit code.
fn use_from_c(fake: &Fake, archive: &Path) -> Option<i32> {
    let tools = apple_tools(&std::env::var("HOME").unwrap()).unwrap();
    let source = "unsigned char sum(void), again(void);\nint two(void) { return 100; }\n\
                  int main(void) { return two() + sum() + 2 * again(); }\n";
    write(&fake.folder.join("main.c"), source);
    let mut clang = Command::new(&tools.clang);
    clang.arg("-isysroot").arg(&tools.sdk);
    clang.arg(format!("--ld-path={}", tools.ld.display()));
    clang.args(["-mmacosx-version-min=14.4", "-o", "main", "main.c"]);
    support::build_command(clang.arg(archive).current_dir(&fake.folder));
    let status = Command::new(fake.folder.join("main")).status().unwrap();
    status.code()
}

/// The names that an archive gives to whoever links it.
fn exports(archive: &Path) -> String {
    let tools = apple_tools(&std::env::var("HOME").unwrap()).unwrap();
    let mut nm = Command::new(tools.clang.with_file_name("nm"));
    let output = nm.arg("-gUj").arg(archive).output().unwrap();
    assert!(output.status.success(), "{}", errors_of(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let names = text.lines().filter(|line| line.starts_with('_'));
    names.collect::<Vec<_>>().join(" ")
}

#[test]
fn a_c_program_uses_a_library() {
    // The second name is written as the linker has it.
    let fake = library("library-used", &["sum", "\u{1}_again"], Value::Null);
    let built = |level: &str| -> PathBuf {
        let folder = fake.folder.join("program/build").join(level);
        folder.join("libapp.a")
    };
    for (options, level) in [(&[][..], "dev"), (&["--release"][..], "release")] {
        build(&fake, options);
        let archive = built(level);
        assert_eq!(exports(&archive), "_again _sum");
        // It brings the framework and the library of C++ along.
        assert_eq!(use_from_c(&fake, &archive), Some(118), "{level}");
        let before = (
            fs::read(&archive).unwrap(),
            fs::metadata(&archive).unwrap().ino(),
        );
        build(&fake, options);
        let after = (
            fs::read(&archive).unwrap(),
            fs::metadata(&archive).unwrap().ino(),
        );
        assert!(before == after, "the same library was written again");
    }
}

/// What the compiler writes beside the MIR of a crate gets to LLVM here too.
#[test]
fn what_a_function_of_a_library_borrows_is_in_its_module() {
    let fake = library("library-references", &["sum"], Value::Null);
    let mut app = Borrower::new("app");
    let mut it = Builder::new(&[], ty::u8());
    let value = app.call(&mut it);
    let reads = it.give(value);
    let path = app.own.path("reads_it");
    let crossing = Crossing::entry(&path, &reads, Some("sum"));
    app.own.record(&path, &crossing.record());
    app.own.function("reads_it", reads);
    app.write(&fake, "app", true);
    build(&fake, &[]);
    let before = fake.objects();
    app.write(&fake, "app", false);
    build(&fake, &[]);
    assert!(fake.objects() > before, "its modules are the same");
}

/// Has the manifest name this target, with the oldest system that it can have.
fn retarget(fake: &Fake, target: &str) {
    let text = fs::read_to_string(fake.manifest()).unwrap();
    let text = text
        .replace("aarch64-macos", target)
        .replace("14.4", "17.4");
    write(&fake.manifest(), text);
}

/// The runtime of the toolchain is for macOS, so one that was linked here would end this with an error of the linker.
#[test]
fn a_library_for_ios_has_only_code_for_ios() {
    const SOURCE: &str = "#import <UIKit/UIKit.h>\nunsigned char sum(void);\n\
                          @interface App : UIResponder <UIApplicationDelegate>\n@end\n@implementation App\n@end\n\
                          int main(int count, char **words) {\n\
                          return UIApplicationMain(count, words, nil, sum() ? @\"App\" : nil);\n}\n";
    for (target, name, platform) in [
        (Target::Aarch64Ios, "aarch64-ios", "IOS"),
        (
            Target::Aarch64IosSimulator,
            "aarch64-ios-simulator",
            "IOSSIMULATOR",
        ),
    ] {
        let fake = library(&format!("library-{name}"), &["sum"], Value::Null);
        retarget(&fake, name);
        let tools = tools_for(target, &std::env::var("HOME").unwrap()).unwrap();
        for (options, level) in [(&[][..], "dev"), (&["--release"][..], "release")] {
            build(&fake, options);
            let archive = fake.folder.join(format!("program/build/{level}/libapp.a"));
            assert_eq!(exports(&archive), "_sum");

            write(&fake.folder.join("main.m"), SOURCE);
            let mut clang = Command::new(&tools.clang);
            clang.arg("-isysroot").arg(&tools.sdk);
            clang.arg(format!("--ld-path={}", tools.ld.display()));
            clang.arg(match target {
                Target::Aarch64IosSimulator => "--target=arm64-apple-ios17.4-simulator",
                _ => "--target=arm64-apple-ios17.4",
            });
            clang.args(["-o", "main", "main.m", "-framework", "UIKit"]);
            support::build_command(clang.arg(&archive).current_dir(&fake.folder));
            let mut otool = Command::new(tools.clang.with_file_name("otool"));
            let output = otool
                .arg("-lv")
                .arg(fake.folder.join("main"))
                .output()
                .unwrap();
            let commands = String::from_utf8(output.stdout).unwrap();
            for line in [format!(" platform {platform}\n"), "    minos 17.4\n".into()] {
                assert!(commands.contains(&line), "{line:?} isn't in:\n{commands}");
            }
        }
    }
}

/// An app has a `main` of its own on iOS, and nothing of it runs on this computer.
#[test]
fn what_ios_can_not_have() {
    let fake = Fake::new("library-ios-refused", &[("app", &["core"])]);
    retarget(&fake, "aarch64-ios");
    let refuses = |command: &mut Command, said: &str| {
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{command:?}");
        assert_eq!(errors_of(&output).trim_end(), format!("error: {said}"));
    };
    let main = "`app` has a main, and only a library can be built for `aarch64-ios`, where the main is that of an app";
    refuses(&mut fake.command(&["build"]), main);
    refuses(&mut fake.command(&["run"]), main);
    let elsewhere =
        "this runs only on `aarch64-macos`, and the target of the manifest is `aarch64-ios`";
    // The name of the crate comes before all options.
    for words in [&["test", "app"][..], &["prove", "--program", "app"]] {
        let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
        command.args(words).arg("--store").arg(fake.store());
        refuses(command.arg("--manifest").arg(fake.manifest()), elsewhere);
    }
}

#[test]
fn what_a_library_can_not_have() {
    let bundle = object(vec![
        ("name", Value::Text("App".into())),
        ("identifier", Value::Text("com.example.app".into())),
        ("info", object(vec![])),
    ]);
    let plain = library("library-refused", &["sum"], Value::Null);
    let app = library("library-app", &["sum"], bundle);
    let refuses = |fake: &Fake, words: &[&str], code: i32, said: &str| {
        let output = fake.vrc(words);
        assert_eq!(output.status.code(), Some(code), "{words:?}");
        assert_eq!(errors_of(&output).trim_end(), said);
    };
    let only = "error: `app` is a library, and only a program with a main can be";
    let checked = format!("{only} checked while it runs");
    refuses(&plain, &["build", "--sanitize", "thread"], 1, &checked);
    let debugged = format!("{only} given debug information of its own");
    refuses(&plain, &["build", "--dsym"], 1, &debugged);
    refuses(&app, &["build"], 1, &format!("{only} put in an app"));
    let run = "vrc run: `app` is a library, which has no main";
    refuses(&plain, &["run"], 2, run);

    let named = library("library-named", &["a sum"], Value::Null);
    let said = "error: the library `app` can't export \"a sum\", since the linker can't be told of a name like this";
    refuses(&named, &["build"], 1, said);
}
