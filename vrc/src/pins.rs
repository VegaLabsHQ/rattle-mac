//! The pinned tools that this program was built to use.

use crate::files::{cannot, hash};
use crate::json::{self, Value};
use crate::manifest::Target;
use std::path::{Path, PathBuf};
use translate::sha256;

/// The one file that says which tools this repository trusts, as it was when this program was built.
const PINS: &str = include_str!("../../pins/pins.json");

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

/// The hash of the list of files in a copy, which the script with this name makes. Fails unless it is this one.
fn check_copy(folder: &Path, pinned: &str, script: &str) -> Result<String, String> {
    let list = folder.join("files.txt");
    let advice = format!("To make the copy or to check all of it, run: node pins/{script}");
    let found =
        hash(&list).map_err(|error| format!("{}. {advice}", cannot("read", &list, error)))?;
    if found != pinned {
        let list = list.display();
        return Err(format!(
            "{list} has SHA-256 {found}, and not the pinned {pinned}. {advice}"
        ));
    }
    Ok(found)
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
    let found = check_copy(&folder, text_at(&pins, &["ios", "sha256"]), "ios.ts")?;
    tools.sdk = folder.join(name);
    tools.hash = sha256::hex(format!("{} {found}", tools.hash).as_bytes());
    Ok(tools)
}

/// Finds this copy with the SDK of macOS.
///
/// # Errors
///
/// If there is none, or if it isn't the pinned one.
pub fn apple_tools(home: &str) -> Result<AppleTools, String> {
    let pins = json::parse(PINS).expect("a test reads the pins");
    let version = text_at(&pins, &["tools", "clang"]);
    let folder = PathBuf::from(home)
        .join(".vega/toolchains")
        .join(format!("apple-{version}"));
    let found = check_copy(&folder, text_at(&pins, &["apple", "sha256"]), "apple.ts")?;
    let programs = folder.join("tc/usr/bin");
    Ok(AppleTools {
        clang: programs.join("clang"),
        ld: programs.join("ld"),
        libtool: programs.join("libtool"),
        dsymutil: programs.join("dsymutil"),
        sdk: folder.join("sdk"),
        hash: found,
    })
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
