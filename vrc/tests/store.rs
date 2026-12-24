//! The store: what runs share, what is left of one that was killed, and what `vrc clean` takes away.

mod support;

use std::fs::{self, File, FileTimes, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};
use support::{Fake, Unsealed, errors_of, folder, paths_in, until, write};
use vrc::store::clean::{Cleaned, Limits, clean};
use vrc::store::{Kind, Run};

const DAY: Duration = Duration::from_secs(86400);
const MIB: u64 = 1 << 20;

/// Keeps entries for ever, however large they are.
const ALL: Limits = Limits {
    unused: Duration::from_secs(1 << 40),
    bytes: u64::MAX,
};

/// A key like those of the store, for each number.
fn key(number: usize) -> String {
    format!("{number:064x}")
}

fn age(path: &Path, days: u32) {
    let time = SystemTime::now() - days * DAY;
    let times = FileTimes::new().set_modified(time);
    File::open(path).unwrap().set_times(times).unwrap();
}

/// Makes an entry with a file of 1 MiB that was used last so many days ago.
fn entry(store: &Path, kind: &str, name: &str, days: u32) -> PathBuf {
    let path = store.join(kind).join(name);
    write(&path.join("file.o"), vec![1; MIB as usize]);
    age(&path, days);
    path
}

fn names_in(folder: &Path) -> Vec<String> {
    let name = |path: &PathBuf| path.file_name().unwrap().to_str().unwrap().to_string();
    paths_in(folder).iter().map(name).collect()
}

#[test]
fn what_is_stored_is_found_with_the_same_bytes() {
    let store = folder("store-found");
    let run = Run::start(&store).unwrap();
    let own = run.make_folder("own").unwrap();
    let [first, second] = ["a.rti", "a.rtc"].map(|name| own.join(name));
    write(&first, "one");
    write(&second, "two");
    let files = [first.as_path(), second.as_path()];
    let hashes = run.put(Kind::Interfaces, &key(1), &files).unwrap();
    assert_eq!(
        hashes,
        [b"one", b"two"].map(|bytes| translate::sha256::hex(bytes))
    );

    let other = Run::start(&store).unwrap();
    let place = other.make_folder("other").unwrap();
    let [first, second] = ["b.rti", "b.rtc"].map(|name| place.join(name));
    let found = other
        .find(Kind::Interfaces, &key(1), &[&first, &second])
        .unwrap();
    assert_eq!(found, Some(hashes));
    assert_eq!(
        [fs::read(&first).unwrap(), fs::read(&second).unwrap()],
        [b"one", b"two"]
    );
    // Under another key or as something else, there is nothing.
    assert_eq!(
        other.find(Kind::Interfaces, &key(2), &[&first]).unwrap(),
        None
    );
    assert_eq!(other.find(Kind::Bodies, &key(1), &[&first]).unwrap(), None);
    assert!(
        !first.exists(),
        "whoever makes the file now has to be able to write it"
    );
}

#[test]
fn runs_that_store_the_same_at_once_leave_one_whole_entry() {
    let store = folder("store-at-once");
    let put_some = || {
        for number in 0..50 {
            let run = Run::start(&store).unwrap();
            let file = run.make_folder("own").unwrap().join("a.o");
            write(&file, format!("object {}", number % 5));
            run.put(Kind::Objects, &key(number % 5), &[&file]).unwrap();
            assert!(
                run.find(Kind::Objects, &key(number % 5), &[&file])
                    .unwrap()
                    .is_some()
            );
        }
    };
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(put_some);
        }
    });
    assert_eq!(
        names_in(&store.join("objects")),
        (0..5).map(key).collect::<Vec<_>>()
    );
    let whole = |number: usize| paths_in(&store.join("objects").join(key(number))).len() == 1;
    assert!((0..5).all(whole));
    assert_eq!(names_in(&store.join("running")), ["gate"]);
}

#[test]
fn what_a_dead_run_has_left_goes_and_what_a_live_one_has_stays() {
    let store = folder("store-left");
    let live = Run::start(&store).unwrap();
    let own = live.make_folder("own").unwrap();
    let running = store.join("running");
    // One that was killed at work, one that was killed as it ended, and what the Finder leaves everywhere
    write(&running.join("1-1/lock"), "");
    write(&running.join("1-1/objects/a.ll"), "module");
    write(&running.join("2-2/objects/a.ll"), "module");
    write(&running.join(".DS_Store"), "");
    let next = Run::start(&store).unwrap();
    assert!(own.exists());
    let names = names_in(&running);
    assert_eq!(names.len(), 4, "{names:?}");
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with(&std::process::id().to_string()))
            .count(),
        2
    );
    assert!(next.earliest() <= live.earliest() && live.earliest() <= SystemTime::now());
    drop(next);
    drop(live);
    assert_eq!(names_in(&running), [".DS_Store", "gate"]);
}

#[test]
fn programs_of_a_dead_run_that_still_write_stop_nobody() {
    let store = folder("store-orphans");
    for number in 0..10 {
        let own = store.join("running").join(format!("{number}-1"));
        write(&own.join("lock"), "");
        fs::create_dir(own.join("objects")).unwrap();
        // It works in that folder, wherever that is moved to.
        let mut orphan = Command::new("/bin/sh");
        let writes = "for i in $(seq 1 400); do echo object > $i.o; done";
        orphan.args(["-c", writes]).stderr(Stdio::null());
        let mut orphan = orphan.current_dir(own.join("objects")).spawn().unwrap();
        until("it writes", || own.join("objects/1.o").exists());
        drop(Run::start(&store).unwrap());
        assert_eq!(names_in(&store.join("running")), ["gate"]);
        orphan.wait().unwrap();
    }
}

#[test]
fn entries_go_that_nobody_has_used_for_long() {
    let store = folder("clean-days");
    for days in [0, 1, 5, 40] {
        entry(&store, "objects", &key(days as usize), days);
        entry(&store, "bodies", &key(days as usize), days);
    }
    let limits = Limits {
        unused: 3 * DAY,
        ..ALL
    };
    let Cleaned { removed, left } = clean(&Run::start(&store).unwrap(), limits).unwrap();
    assert_eq!((removed.entries, removed.bytes), (4, 4 * MIB));
    assert_eq!((left.entries, left.bytes), (4, 4 * MIB));
    for kind in ["objects", "bodies"] {
        assert_eq!(names_in(&store.join(kind)), [key(0), key(1)]);
    }
}

#[test]
fn a_store_that_is_too_large_loses_what_was_used_longest_ago() {
    let store = folder("clean-size");
    for days in 1..=10 {
        entry(
            &store,
            ["objects", "bodies"][days % 2],
            &key(days),
            days as u32,
        );
    }
    let limits = Limits {
        bytes: 4 * MIB + MIB / 2,
        ..ALL
    };
    let Cleaned { removed, left } = clean(&Run::start(&store).unwrap(), limits).unwrap();
    assert_eq!((removed.entries, left.entries, left.bytes), (6, 4, 4 * MIB));
    assert_eq!(names_in(&store.join("objects")), [key(2), key(4)]);
    assert_eq!(names_in(&store.join("bodies")), [key(1), key(3)]);
}

#[test]
fn what_takes_hours_to_make_stays_twice() {
    let store = folder("clean-costly");
    let _unsealed = Unsealed(&store);
    for kind in ["antt", "proofs"] {
        for days in 1..=4 {
            let path = entry(&store, kind, &key(days), 100 * days as u32);
            // As `chain/antt.ts` leaves its own
            write(&path.join("deep/file"), "x");
            for each in [path.join("deep"), path.clone()] {
                fs::set_permissions(&each, Permissions::from_mode(0o555)).unwrap();
            }
            age(&path, 100 * days as u32);
        }
    }
    // One that was never finished is no entry that anyone can use.
    entry(&store, "antt", &format!("{}.partial-1", key(5)), 50);
    let nothing = Limits {
        unused: Duration::ZERO,
        bytes: 0,
    };
    let Cleaned { removed, left } = clean(&Run::start(&store).unwrap(), nothing).unwrap();
    assert_eq!((removed.entries, left.entries), (5, 4));
    for kind in ["antt", "proofs"] {
        assert_eq!(names_in(&store.join(kind)), [key(1), key(2)]);
    }
    assert_eq!(names_in(&store.join("running")), ["gate"]);
}

#[test]
fn what_a_run_has_used_stays_until_it_ends() {
    let store = folder("clean-used");
    let run = Run::start(&store).unwrap();
    let file = run.make_folder("own").unwrap().join("a.o");
    write(&file, "object");
    run.put(Kind::Objects, &key(1), &[&file]).unwrap();
    run.put(Kind::Objects, &key(2), &[&file]).unwrap();
    drop(run);
    for number in [1, 2] {
        age(&store.join("objects").join(key(number)), 9);
    }
    let run = Run::start(&store).unwrap();
    let file = run.make_folder("own").unwrap().join("a.o");
    assert!(
        run.find(Kind::Objects, &key(1), &[&file])
            .unwrap()
            .is_some()
    );
    let nothing = Limits {
        unused: Duration::ZERO,
        bytes: 0,
    };
    // Another process cleans up, twice.
    for _ in 0..2 {
        clean(&Run::start(&store).unwrap(), nothing).unwrap();
        assert_eq!(names_in(&store.join("objects")), [key(1)]);
    }
    drop(run);
    clean(&Run::start(&store).unwrap(), nothing).unwrap();
    assert!(names_in(&store.join("objects")).is_empty());
}

#[test]
fn the_command_cleans_while_a_build_runs_that_then_succeeds() {
    let fake = Fake::new(
        "clean-command",
        &[
            ("low", &["core"]),
            ("middle", &["low"]),
            ("app", &["middle"]),
        ],
    );
    for number in 0..30 {
        entry(&fake.store(), "objects", &key(number), number as u32);
    }
    let clean = |days: &str, most: &str| {
        let vrc = fake.folder.join("toolchain/bin/vrc");
        let mut command = Command::new(vrc);
        command.args(["clean", "--days", days, "--max-gib", most, "--store"]);
        command.arg(fake.store()).output().unwrap()
    };
    // Each step of the build takes a moment, and all that it has used until then may be gone from the store.
    for name in ["low", "middle", "app"] {
        fake.before(name, "interface", "sleep 0.3\n");
        fake.before(name, "bodies", "sleep 0.3\n");
    }
    let mut build = fake.start(&["check"]);
    until("the build has started", || !fake.log().is_empty());
    // 10 MiB, of which 30 are there
    let output = clean("1000", "0.00977");
    let said = String::from_utf8(output.stdout.clone()).unwrap();
    assert!(output.status.success(), "{}", errors_of(&output));
    assert!(
        said.starts_with("removed 20 entries with 0.02 GiB, "),
        "{said}"
    );
    assert_eq!(names_in(&fake.store().join("objects")).len(), 10);
    let mut count = 0;
    while build.try_wait().unwrap().is_none() {
        assert!(clean("0", "0").status.success());
        count += 1;
    }
    let output = build.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", errors_of(&output));
    assert!(
        count > 3,
        "the store was cleaned only {count} times meanwhile"
    );
    // What the build made is there, as nothing has cleaned up since, or only what is made anew is missing.
    assert!(clean("0", "0").status.success());
    assert!(fake.entries().is_empty());
    let steps = fake.steps(&["check"]);
    assert_eq!(steps.len(), 6);
}

#[test]
fn the_command_counts_in_days() {
    let fake = Fake::new("clean-in-days", &[("app", &["core"])]);
    for days in [2, 4] {
        entry(&fake.store(), "objects", &key(days), days as u32);
    }
    let mut command = Command::new(fake.folder.join("toolchain/bin/vrc"));
    command.args(["clean", "--days", "3", "--max-gib", "1000", "--store"]);
    support::succeed(command.arg(fake.store()));
    assert_eq!(names_in(&fake.store().join("objects")), [key(2)]);
}

#[test]
fn the_command_needs_both_limits() {
    let fake = Fake::new("clean-limits", &[("app", &["core"])]);
    let vrc = fake.folder.join("toolchain/bin/vrc");
    for words in [
        &["--days", "3"][..],
        &["--max-gib", "3"],
        &["--days", "-1", "--max-gib", "3"],
        &["--days", "x", "--max-gib", "3"],
    ] {
        let output = Command::new(&vrc)
            .arg("clean")
            .args(words)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{words:?}");
        assert!(
            errors_of(&output).contains("has to be there, with a number"),
            "{words:?}"
        );
    }
}
