//! What `vrc` checks before it uses a toolchain that was installed from a release, and what it says of one that isn't a release.

mod support;

use std::fs::{self, Permissions};
use std::num::NonZeroUsize;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use support::{DEVELOPMENT, Fake, errors_of, object, write};
use translate::sha256;
use vrc::files::hash;
use vrc::json::Value;
use vrc::pins::Release;
use vrc::toolchain::Toolchain;

const CLANG: &str = "clang-1.2.3";

/// The list of the files in a copy of Apple's tools.
const COPIED: &str = "file 0 tc/usr/bin/clang\nfile 1 sdk/SDKSettings.plist\n";

/// A toolchain that looks as if it was installed from a release, and a home folder with the copy of Apple's tools for it.
struct Installed {
    fake: Fake,
    home: PathBuf,
}

impl Installed {
    fn new(name: &str) -> Self {
        let fake = Fake::new(name, &[("app", &["core"])]);
        let home = fake.folder.join("home");
        let own = Installed { fake, home };
        for path in [
            "runtime/start.o",
            "runtime/runtime.h",
            "harness/plain.rt",
            "harness/proofs/Lib.antt",
            "library/core/src/lib.rt",
            "pins/apple.ts",
            "judged.json",
            "proofs/library.json",
            "proofs/core.theorem",
        ] {
            write(&own.toolchain().join(path), path);
        }
        write(&own.copy(), COPIED);
        own.install(&own.listed());
        own
    }

    fn toolchain(&self) -> PathBuf {
        self.fake.folder.join("toolchain")
    }

    /// The list in the copy of Apple's tools.
    fn copy(&self) -> PathBuf {
        let folder = format!(".vega/toolchains/apple-{CLANG}/files.txt");
        self.home.join(folder)
    }

    /// The path and the hash of each file that is there now.
    fn listed(&self) -> Vec<(String, String)> {
        let toolchain = self.toolchain();
        let (mut folders, mut files) = (vec![toolchain.clone()], Vec::new());
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let name = path.strip_prefix(&toolchain).unwrap().to_str().unwrap();
                if !["manifest.json", "installed.txt"].contains(&name) {
                    files.push((name.to_string(), hash(&path).unwrap()));
                }
            }
        }
        files
    }

    /// Writes a manifest with these files, and notes that it is installed.
    fn install(&self, files: &[(String, String)]) {
        let text = |text: &str| Value::Text(text.to_string());
        let files = files
            .iter()
            .map(|(path, hash)| object(vec![("path", text(path)), ("sha256", text(hash))]));
        let manifest = object(vec![
            ("format", Value::Number(1.0)),
            ("tools", object(vec![("clang", text(CLANG))])),
            (
                "apple",
                object(vec![("sha256", text(&sha256::hex(COPIED.as_bytes())))]),
            ),
            ("files", Value::List(files.collect())),
        ]);
        self.write_manifest(&manifest.to_string());
    }

    fn write_manifest(&self, text: &str) {
        write(&self.toolchain().join("manifest.json"), text);
        let hash = format!("{}\n", sha256::hex(text.as_bytes()));
        write(&self.toolchain().join("installed.txt"), hash);
    }

    fn check(&self) -> Output {
        let mut command = self.fake.command(&["check"]);
        command.env("HOME", &self.home).output().unwrap()
    }

    /// What `vrc check` says, which has to refuse the toolchain before it compiles anything.
    fn refusal(&self) -> String {
        self.fake.forget();
        let output = self.check();
        let said = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert!(said.starts_with("error: "), "{said}");
        assert!(self.fake.log().is_empty(), "{said}");
        said
    }

    /// Puts another file into the place of one. An edit would reach `vrc` itself, which is a link.
    fn replace(&self, path: &str, bytes: &[u8]) {
        let path = self.toolchain().join(path);
        fs::remove_file(&path).unwrap();
        fs::write(&path, bytes).unwrap();
    }
}

#[test]
fn pins_hold_for_a_release_as_it_was_made() {
    let own = Installed::new("release-whole");
    let output = own.check();
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{said}");
    assert!(said.starts_with("vrc: checked the program in "), "{said}");
    // These are for readers and for other programs, and the proofs have a list of their own.
    for path in [
        "library/core/src/lib.rt",
        "pins/apple.ts",
        "proofs/core.theorem",
    ] {
        own.replace(path, b"another");
    }
    assert!(own.check().status.success());
}

#[test]
fn only_what_is_still_to_be_used_has_to_stay_as_it_is() {
    let own = Installed::new("release-stays");
    let home = own.home.to_str().unwrap();
    let read = || Toolchain::read(&own.toolchain(), home, NonZeroUsize::MIN).unwrap();
    let toolchain = read();
    // Whoever makes another link to this `vrc` changes what the system says of it, and not what it is.
    let link = own.fake.folder.join("vrc");
    fs::hard_link(own.toolchain().join("bin/vrc"), link).unwrap();
    assert!(toolchain.is_current());
    for path in [
        "bin/rattle",
        "library/alloc.bodies",
        "runtime/start.o",
        "harness/plain.rt",
    ] {
        let path = own.toolchain().join(path);
        let bytes = fs::read(&path).unwrap();
        let toolchain = read();
        fs::write(&path, bytes).unwrap();
        assert!(!toolchain.is_current(), "{}", path.display());
    }
}

#[test]
fn a_toolchain_in_development_is_named_on_the_first_line() {
    let fake = Fake::new("release-none", &[("app", &["core"])]);
    fake.compile_runtime("start.c");
    write(&fake.manifest(), "{}");
    for words in [
        &["check"][..],
        &["build"],
        &["run"],
        &["test", "app"],
        &["prove", "app"],
    ] {
        // The name of a crate has to come before the options.
        let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
        command.args(words).arg("--manifest").arg(fake.manifest());
        let output = command.arg("--store").arg(fake.store()).output().unwrap();
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.starts_with(DEVELOPMENT), "{words:?}: {said}");
        assert_eq!(said.matches(DEVELOPMENT).count(), 1, "{words:?}: {said}");
    }
}

#[test]
fn pins_refuse_a_file_with_another_byte() {
    let own = Installed::new("release-byte");
    let listed = own.listed();
    for path in [
        "bin/rattle",
        "library/core.interface",
        "library/std.codegen-interface",
        "library/alloc.bodies",
        "runtime/start.o",
        "harness/plain.rt",
        "harness/proofs/Lib.antt",
        "judged.json",
        "proofs/library.json",
    ] {
        let right = fs::read(own.toolchain().join(path)).unwrap();
        let mut wrong = right.clone();
        *wrong.last_mut().unwrap() ^= 1;
        own.replace(path, &wrong);
        let said = own.refusal();
        let (found, hash) = (sha256::hex(&wrong), sha256::hex(&right));
        let expected = format!("error: {path} of the toolchain has SHA-256 {found}, and ");
        assert!(said.starts_with(&expected), "{said}");
        assert!(said.contains(&format!(" says {hash}. ")), "{said}");
        assert!(said.contains("install the release again"), "{said}");
        own.replace(path, &right);
        if path == "bin/rattle" {
            let mode = Permissions::from_mode(0o755);
            fs::set_permissions(own.toolchain().join(path), mode).unwrap();
        }
    }
    assert!(own.check().status.success());
    // macOS doesn't start a program with another byte, so here the list is what differs.
    let of_another = |(path, hash): &(String, String)| {
        let hash = if path == "bin/vrc" {
            sha256::hex(b"another")
        } else {
            hash.clone()
        };
        (path.clone(), hash)
    };
    own.install(&listed.iter().map(of_another).collect::<Vec<_>>());
    let said = own.refusal();
    assert!(
        said.starts_with("error: bin/vrc of the toolchain"),
        "{said}"
    );
}

#[test]
fn pins_refuse_a_file_that_the_manifest_does_not_name_or_that_is_missing() {
    let own = Installed::new("release-more");
    let listed = own.listed();
    for path in ["runtime/start.o", "judged.json", "proofs/library.json"] {
        let others = listed.iter().filter(|(own, _)| own != path).cloned();
        own.install(&others.collect::<Vec<_>>());
        let said = own.refusal();
        let expected = format!("error: the toolchain has {path}, and ");
        assert!(said.starts_with(&expected), "{said}");
    }
    own.install(&listed);
    for path in ["runtime/start.o", "judged.json", "harness/plain.rt"] {
        let text = fs::read(own.toolchain().join(path)).unwrap();
        fs::remove_file(own.toolchain().join(path)).unwrap();
        let said = own.refusal();
        assert!(said.contains(path), "{said}");
        assert!(said.contains("No such file"), "{said}");
        write(&own.toolchain().join(path), text);
    }
    assert!(own.check().status.success());
}

#[test]
fn pins_refuse_another_clang_or_another_sdk() {
    let own = Installed::new("release-apple");
    let script = own.toolchain().join("pins/apple.ts");
    let advice = format!("run: node {}\n", script.display());
    // The copy of this clang has another SDK.
    let other = COPIED.replace("file 1", "file 2");
    write(&own.copy(), &other);
    let said = own.refusal();
    let (found, pinned) = (
        sha256::hex(other.as_bytes()),
        sha256::hex(COPIED.as_bytes()),
    );
    let both = format!("has SHA-256 {found}, and not the pinned {pinned}. ");
    assert!(said.contains(&both), "{said}");
    assert!(said.contains(&advice), "{said}");
    // There is only the copy of another clang.
    let copies = own.home.join(".vega/toolchains");
    let (this, that) = (format!("apple-{CLANG}"), "apple-clang-1.2.4");
    fs::rename(copies.join(this), copies.join(that)).unwrap();
    let said = own.refusal();
    assert!(said.contains(CLANG), "{said}");
    assert!(said.contains("No such file"), "{said}");
    assert!(said.contains(&advice), "{said}");
}

#[test]
fn pins_refuse_a_vrc_with_weak_atomics() {
    let own = Installed::new("release-weak");
    let home = own.home.to_str().unwrap();
    let of = |folder: &Path, variant| Release::of(folder, variant, home);
    assert!(of(&own.toolchain(), "").unwrap().is_some());
    let said = of(&own.toolchain(), " weak-atomics").err().unwrap();
    assert!(said.contains("built with weak-atomics"), "{said}");
    // The tests use one in a toolchain that is no release.
    own.write_manifest(r#"{"format":1,"development":true}"#);
    assert!(of(&own.toolchain(), " weak-atomics").unwrap().is_none());
}

#[test]
fn pins_refuse_what_was_not_installed_to_the_end() {
    let own = Installed::new("release-partly");
    let note = own.toolchain().join("installed.txt");
    write(&note, sha256::hex(b"another"));
    assert!(own.refusal().contains("installed.txt has another hash"));
    fs::remove_file(&note).unwrap();
    let said = own.refusal();
    assert!(said.contains("installed.txt is missing"), "{said}");
    let manifest = own.toolchain().join("manifest.json");
    for (text, expected) in [
        (r#"{"format":2,"development":true}"#, "only the format 1"),
        (
            r#"{"format":1,"development":false}"#,
            "no text at tools.clang",
        ),
        ("{", "1:2: "),
    ] {
        own.write_manifest(text);
        let said = own.refusal();
        assert!(said.contains(expected), "{said}");
        assert!(said.contains(manifest.to_str().unwrap()), "{said}");
    }
    fs::remove_file(manifest).unwrap();
    let said = errors_of(&own.check());
    assert!(said.contains("run: node chain/patched.ts"), "{said}");
}
