//! The pinned tools that this program was built to use, and the list of what a released toolchain has.

use crate::files::{cannot, hash, if_there};
use crate::json::{self, Value};
use crate::manifest::Target;
use crate::schedule::map;
use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::thread::available_parallelism;
use translate::sha256;

/// The one file that says which tools this repository trusts, as it was when this program was built.
const PINS: &str = include_str!("../../pins/pins.json");

/// What a toolchain says of itself. `chain/toolchain.ts` and `chain/release.ts` write it.
const MANIFEST: &str = "manifest.json";

/// What is written last into a released toolchain when it is installed: the hash of its manifest. So a folder that has only a
/// part of the files is never used.
const INSTALLED: &str = "installed.txt";

/// The version of the format of the manifest.
const FORMAT: f64 = 1.0;

/// What a released toolchain has.
pub struct Release {
    manifest: PathBuf,
    /// The SHA-256 of each file, by its path from the folder of the toolchain
    files: BTreeMap<String, String>,
}

impl Release {
    /// Reads what the toolchain in a folder says of itself, and gives nothing if somebody works on that one. Otherwise
    /// this program must be of this `variant`, which has no name, and the home folder must have the copy of Apple's tools
    /// that the toolchain was made with.
    ///
    /// # Errors
    ///
    /// If one of these isn't so, or if the toolchain isn't whole.
    pub fn of(folder: &Path, variant: &str, home: &str) -> Result<Option<Self>, String> {
        let manifest = folder.join(MANIFEST);
        let bytes = fs::read(&manifest).map_err(|error| {
            let problem = cannot("read", &manifest, error);
            format!("{problem}. To make the toolchain of a worktree, run: node chain/patched.ts")
        })?;
        let wrong = |what: &str| cannot("use", &manifest, what);
        let text = std::str::from_utf8(&bytes).map_err(|_| wrong("it isn't UTF-8"))?;
        let said = json::parse(text).map_err(|error| wrong(&error.to_string()))?;
        if said.get("format") != Some(&Value::Number(FORMAT)) {
            return Err(wrong(&format!("this vrc reads only the format {FORMAT}")));
        }
        if said.get("development") == Some(&Value::Bool(true)) {
            return Ok(None);
        }
        if !variant.is_empty() {
            let why = format!(
                "this vrc was built with{variant}, which only tests may use, and this is a release"
            );
            return Err(wrong(&why));
        }
        let installed = folder.join(INSTALLED);
        let found = if_there(fs::read_to_string(&installed))
            .map_err(|error| cannot("read", &installed, error))?;
        let own = sha256::hex(&bytes);
        if found.as_deref().map(str::trim_end) != Some(&own) {
            let found = found
                .as_deref()
                .map_or("is missing", |_| "has another hash");
            return Err(format!(
                "{} {found}, and the manifest has SHA-256 {own}. So the toolchain wasn't installed to the end, or was changed \
                 since. {AGAIN}",
                installed.display()
            ));
        }
        let text_in = |path: &[&str]| match path.iter().try_fold(&said, |it, name| it.get(name)) {
            Some(Value::Text(text)) => Ok(text.as_str()),
            _ => Err(wrong(&format!("it has no text at {}", path.join(".")))),
        };
        let tools = apple_folder(home, text_in(&["tools", "clang"])?);
        check_copy(&tools, text_in(&["apple", "sha256"])?, "apple.ts")?;
        let Some(Value::List(listed)) = said.get("files") else {
            return Err(wrong("it has no list of files"));
        };
        let mut files = BTreeMap::new();
        for file in listed {
            let (Some(Value::Text(path)), Some(Value::Text(hash))) =
                (file.get("path"), file.get("sha256"))
            else {
                return Err(wrong("a file in it has no path or no hash"));
            };
            files.insert(path.clone(), hash.clone());
        }
        Ok(Some(Release { manifest, files }))
    }

    /// The paths of the files that decide what this program does, from the folder of the toolchain. The others are for
    /// readers and for other programs. What is in `proofs/` is checked by its own list when it is copied.
    pub fn used(&self) -> impl Iterator<Item = &str> {
        let is_used = |path: &&str| match path.split_once('/') {
            Some(("bin" | "runtime" | "harness", _)) => true,
            Some(("library", file)) => !file.contains('/'),
            _ => OPTIONAL.contains(path),
        };
        self.files.keys().map(String::as_str).filter(is_used)
    }

    /// Checks the hash that a file was found to have.
    ///
    /// # Errors
    ///
    /// If the manifest has another one for this path, or none.
    pub fn check(&self, path: &str, found: &str) -> Result<(), String> {
        let manifest = self.manifest.display();
        match self.files.get(path) {
            Some(listed) if listed == found => Ok(()),
            Some(listed) => Err(format!(
                "{path} of the toolchain has SHA-256 {found}, and {manifest} says {listed}. {AGAIN}"
            )),
            None => Err(format!(
                "the toolchain has {path}, and {manifest} doesn't name it. {AGAIN}"
            )),
        }
    }
}

/// The files that this program uses if a toolchain has them: the last result of the judge, and the list of the proofs.
pub const OPTIONAL: [&str; 2] = ["judged.json", "proofs/library.json"];

/// What helps if a released toolchain isn't as it was made.
const AGAIN: &str = "Remove its folder and install the release again";

/// Our copy of Apple's clang, linker and SDK. `pins/apple.ts` makes it.
pub struct AppleTools {
    /// The compiler, which also starts the linker
    pub clang: PathBuf,
    /// The linker
    pub ld: PathBuf,
    /// What puts the object of a library into an archive
    pub libtool: PathBuf,
    /// What collects the debug information of a program's objects
    pub dsymutil: PathBuf,
    /// The SDK of what programs are built for
    pub sdk: PathBuf,
    /// The hash of the list of all these files, which has the hash of each
    pub hash: String,
}

/// The list of the files in a copy that a script of ours makes.
const LIST: &str = "files.txt";

/// Reads the list of files in a copy, which the script with this name makes. Fails unless it has this hash.
fn check_copy(folder: &Path, pinned: &str, script: &str) -> Result<String, String> {
    let list = folder.join(LIST);
    let advice = advice_for(script);
    let text = fs::read_to_string(&list)
        .map_err(|error| format!("{}. {advice}", cannot("read", &list, error)))?;
    let found = sha256::hex(text.as_bytes());
    if found != pinned {
        let list = list.display();
        return Err(format!(
            "{list} has SHA-256 {found}, and not the pinned {pinned}. {advice}"
        ));
    }
    Ok(text)
}

/// Compares the programs in a copy, and the files that they have beside them, with its list. Of the SDK only the list is
/// compared: it has 40,000 files, and to read those takes longer than most builds.
fn check_programs(folder: &Path, list: &str, script: &str) -> Result<(), String> {
    let listed = list.lines().filter_map(|line| {
        let (kind, rest) = line.split_once(' ')?;
        let (hash, path) = rest.split_once(' ')?;
        (kind != "link" && path.starts_with("tc/")).then_some((path, hash))
    });
    let listed: Vec<(&str, &str)> = listed.collect();
    let threads = available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let checked = map(&listed, threads, |(path, listed)| {
        let path = folder.join(path);
        let found = hash(&path).map_err(|error| cannot("read", &path, error))?;
        if found == *listed {
            return Ok(());
        }
        let (path, list) = (path.display(), folder.join(LIST));
        Err(format!(
            "{path} has SHA-256 {found}, and {} says {listed}",
            list.display()
        ))
    });
    let all = checked.into_iter().collect::<Result<(), String>>();
    all.map_err(|problem| format!("{problem}. {}", advice_for(script)))
}

/// What helps if a copy isn't there, or isn't as it was made.
fn advice_for(script: &str) -> String {
    format!(
        "To make the copy or to check all of it, run: node {}",
        script_path(script).display()
    )
}

/// Where a script of `pins/` is. A released toolchain has its own, and otherwise this is the one of the worktree.
fn script_path(script: &str) -> PathBuf {
    let own = Path::new("pins").join(script);
    let program = std::env::current_exe().and_then(|path| path.canonicalize());
    let folder = program
        .ok()
        .and_then(|it| Some(it.parent()?.parent()?.join(&own)));
    folder.filter(|path| path.exists()).unwrap_or(own)
}

/// Finds the copy of Apple's tools of the user with this home folder, with the SDK for a target.
///
/// # Errors
///
/// If there is none, or if it isn't the pinned one.
pub fn tools_for(target: Target, home: &str) -> Result<AppleTools, String> {
    let mut tools = apple_tools(home)?;
    let name = match target {
        Target::Aarch64Macos => return Ok(tools),
        Target::Aarch64Ios => "iphoneos",
        Target::Aarch64IosSimulator => "iphonesimulator",
    };
    let pins = json::parse(PINS).expect("a test reads the pins");
    let version = text_at(&pins, &["tools", "sdk"]);
    let folder = PathBuf::from(home)
        .join(".vega/toolchains")
        .join(format!("apple-ios-sdk-{version}"));
    let pinned = text_at(&pins, &["ios", "sha256"]);
    check_copy(&folder, pinned, "ios.ts")?;
    tools.sdk = folder.join(name);
    tools.hash = sha256::hex(format!("{} {pinned}", tools.hash).as_bytes());
    Ok(tools)
}

/// Finds this copy with the SDK of macOS.
///
/// # Errors
///
/// If there is none, if it isn't the pinned one, or if one of its programs isn't what the list of the copy says.
pub fn apple_tools(home: &str) -> Result<AppleTools, String> {
    let pins = json::parse(PINS).expect("a test reads the pins");
    let folder = apple_folder(home, text_at(&pins, &["tools", "clang"]));
    let pinned = text_at(&pins, &["apple", "sha256"]);
    let list = check_copy(&folder, pinned, "apple.ts")?;
    check_programs(&folder, &list, "apple.ts")?;
    let programs = folder.join("tc/usr/bin");
    Ok(AppleTools {
        clang: programs.join("clang"),
        ld: programs.join("ld"),
        libtool: programs.join("libtool"),
        dsymutil: programs.join("dsymutil"),
        sdk: folder.join("sdk"),
        hash: pinned.to_string(),
    })
}

/// Where the copy with this version of clang is.
fn apple_folder(home: &str, clang: &str) -> PathBuf {
    PathBuf::from(home)
        .join(".vega/toolchains")
        .join(format!("apple-{clang}"))
}

/// The folder with the official sources that this program was built for. `node chain/fetch.ts` gets them.
pub fn official_sources(home: &str) -> PathBuf {
    pinned_folder(home, "rattle-official", &["official", "tree"])
}

/// The folder with what the official build made of those sources. `node chain/pack.ts` gets it.
pub fn reference_pack(home: &str) -> PathBuf {
    pinned_folder(home, "rattle-ref", &["pack", "archive", "sha256"])
}

/// A folder that is named after the start of a hash in the pins.
fn pinned_folder(home: &str, name: &str, hash: &[&str]) -> PathBuf {
    let pins = json::parse(PINS).expect("a test reads the pins");
    let hash = text_at(&pins, hash);
    PathBuf::from(home)
        .join(".cache/vega")
        .join(format!("{name}-{}", &hash[..12]))
}

fn text_at<'a>(pins: &'a Value, path: &[&str]) -> &'a str {
    match path.iter().try_fold(pins, |value, name| value.get(name)) {
        Some(Value::Text(text)) => text,
        _ => panic!("pins.json has no text at {}", path.join(".")),
    }
}
