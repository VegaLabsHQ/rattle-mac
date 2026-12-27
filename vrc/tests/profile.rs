//! The flags of clang that nothing else would miss: without them programs are right, but slower.

use vrc::profile::{Level, Profile};

fn has(flags: &[String], wanted: &str) -> bool {
    flags.iter().any(|flag| flag == wanted)
}

#[test]
fn a_development_build_uses_vectors() {
    let dev = Profile::of(Level::Dev, None);
    for flag in ["-O1", "-fvectorize", "-fslp-vectorize"] {
        assert!(has(&dev.compile, flag), "{flag}");
    }
}

/// LLVM looks at 100 uses of a pointer at most, and then gives up on what it was told of a reference.
#[test]
fn a_release_follows_a_pointer_to_all_its_uses() {
    let release = Profile::of(Level::Release, None);
    let limit = "-Wl,-mllvm,-capture-tracking-max-uses-to-explore=1000";
    assert!(has(&release.link, limit), "{:?}", release.link);
}

/// What asks to be inlined isn't too large to be looked at in another module.
#[test]
fn a_release_imports_what_is_inlined() {
    let release = Profile::of(Level::Release, None);
    let limit = format!(
        "-Wl,-mllvm,-import-instr-limit={}",
        translate::INSISTENT_SIZE
    );
    assert!(has(&release.link, &limit), "{:?}", release.link);
}
