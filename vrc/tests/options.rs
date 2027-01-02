//! What the commands take from their command lines, and what a toolchain has to have.

mod support;

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::thread::available_parallelism;
use support::{Fake, write};
use vrc::options::{Common, Words};
use vrc::toolchain::Toolchain;

fn common(words: &[&str]) -> Common {
    let words: Vec<String> = words.iter().map(ToString::to_string).collect();
    let words = Words::read(&words, &Common::FLAGS, &Common::OPTIONS, false).unwrap();
    Common::of(&words).unwrap()
}

/// This only looks at the number. To start as many programs would take all memory.
#[test]
fn no_more_work_at_once_than_there_are_cores() {
    let cores = available_parallelism().unwrap();
    assert_eq!(common(&["--jobs", "1000000"]).jobs, cores);
    assert_eq!(common(&["--jobs", "1"]).jobs, NonZeroUsize::MIN);
    assert_eq!(common(&[]).jobs, cores);
}

#[test]
fn what_is_not_given_has_its_usual_value() {
    let usual = common(&[]);
    assert_eq!(usual.manifest, Path::new("vrc.json"));
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    assert_eq!(usual.store, home.join(".cache/vega/rattle-store"));
    assert!(!usual.is_json);
    let given = common(&["--manifest", "a/b.json", "--json", "--store", "c"]);
    assert_eq!(
        (given.manifest.as_path(), given.store.as_path()),
        (Path::new("a/b.json"), Path::new("c"))
    );
    assert!(given.is_json);
}

/// The order in which a folder has its files depends on the disk, and the linker would keep it.
#[test]
fn the_objects_of_the_runtime_are_in_the_order_of_their_names() {
    let fake = Fake::new("options-runtime", &[("app", &["core"])]);
    let toolchain = fake.folder.join("toolchain");
    let names = [
        "threads", "start", "pages", "calls", "enter", "crash", "gates", "zones", "names", "words",
    ];
    for name in names {
        write(
            &toolchain.join("runtime").join(name).with_extension("o"),
            "object",
        );
    }
    write(&toolchain.join("runtime/runtime.h"), "no object");
    let own = Toolchain::read(&toolchain, &common(&[]).home, NonZeroUsize::MIN).unwrap();
    let mut sorted = names.map(|name| toolchain.join("runtime").join(name).with_extension("o"));
    sorted.sort();
    assert_eq!(own.runtime, sorted);
}
