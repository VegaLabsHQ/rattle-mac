//! The files that a crate is proved from: its sources, and the files for the proof checker beside them.
//!
//! The folder of a crate is the one that has its `src`, or that of its root module if that is in no `src`. In it, `specs/` has what
//! its contracts say, `lemmas/` has what they use, and `proofs/` has the proofs. A crate may have none of these.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use vrc::files::{Stamps, cannot, hash, if_there};
use vrc::sources::{self, Sources};

/// A file for the proof checker.
#[derive(Clone)]
pub struct ProofFile {
    /// The name that others import it by, as the compiler takes it
    pub name: String,
    /// The path from the folder that the compiler works in
    pub path: String,
    /// The SHA-256 of its bytes, as text
    pub hash: String,
}

/// The files of a crate as they were at one moment.
pub struct Inputs {
    /// What the crate is compiled from
    pub sources: Sources,
    /// How many lines the sources have
    pub lines: usize,
    /// What its contracts are made from
    pub specs: Vec<ProofFile>,
    /// All proofs
    pub proofs: Vec<ProofFile>,
    stamps: Stamps,
}

/// A file or a folder, by its path from the one that the compiler works in.
struct Found {
    path: String,
    status: Metadata,
}

impl Inputs {
    /// Reads the files of the crate that has its root module at this path of a folder. Leaves out what is written there meanwhile,
    /// given by the paths that the system has for it.
    pub fn read(folder: &Path, root: &str, outputs: &[PathBuf]) -> Result<Self, String> {
        let sources = sources::read(folder, root, outputs)?;
        let top = root.rsplit_once('/').map_or("", |(top, _)| top);
        // With a slash at the end, unless it is the folder itself.
        let own = match top.strip_suffix("src") {
            Some(own) if own.is_empty() || own.ends_with('/') => own.to_string(),
            _ if top.is_empty() => String::new(),
            _ => format!("{top}/"),
        };
        let mut stamps = Stamps::default();
        let mut proof_files = |part: &str, start: &str| {
            let place = format!("{own}{part}");
            let mut files = Vec::new();
            for Found { path, status } in find(folder, &place, outputs)? {
                let full = folder.join(&path);
                // The time of a folder tells of a file that is added later.
                stamps.add(full.clone(), &status);
                if status.is_dir() || !path.ends_with(".antt") {
                    continue;
                }
                files.push(ProofFile {
                    name: format!("{start}{}", &path[place.len() + 1..]),
                    hash: hash(&full).map_err(|error| cannot("read", &full, error))?,
                    path,
                });
            }
            Ok::<_, String>(files)
        };
        let mut specs = proof_files("specs", "")?;
        specs.extend(proof_files("lemmas", "Lemmas/")?);
        let proofs = proof_files("proofs", "")?;
        // The members of an impl are a part of what the crate promises, though proofs give them.
        let is_of_impl = |it: &&ProofFile| it.name == "Impls.antt" || it.name.starts_with("Impls/");
        let of_impls = proofs.iter().filter(is_of_impl);
        specs.extend(of_impls.map(|it| ProofFile {
            name: format!("../proofs/{}", it.name),
            ..it.clone()
        }));
        Ok(Inputs {
            sources,
            lines: count_lines(folder, root, outputs)?,
            specs,
            proofs,
            stamps,
        })
    }

    /// Whether nothing has written to the files since they were read, and none was added or removed.
    pub fn are_current(&self) -> bool {
        self.sources.are_current() && self.stamps.are_current()
    }
}

/// How many lines the sources of the crate with this root module have.
fn count_lines(folder: &Path, root: &str, outputs: &[PathBuf]) -> Result<usize, String> {
    let mut lines = 0;
    for path in source_files(folder, root, outputs)? {
        let full = folder.join(path);
        let text = fs::read(&full).map_err(|error| cannot("read", &full, error))?;
        lines += text.iter().filter(|byte| **byte == b'\n').count();
    }
    Ok(lines)
}

/// The sources of the crate that has its root module at this path of a folder, by their paths from there. A file that is no module
/// may be among them.
pub fn source_files(folder: &Path, root: &str, outputs: &[PathBuf]) -> Result<Vec<String>, String> {
    let top = root.rsplit_once('/').map_or(".", |(top, _)| top);
    let is_source =
        |it: &Found| it.status.is_file() && (it.path.ends_with(".rs") || it.path.ends_with(".rt"));
    let found = find(folder, top, outputs)?.into_iter().filter(is_source);
    Ok(found
        .map(|it| it.path.strip_prefix("./").unwrap_or(&it.path).to_string())
        .collect())
}

/// All that is in a part of a folder, with that part itself, in the order of the paths. Nothing if there is no such part.
fn find(folder: &Path, place: &str, outputs: &[PathBuf]) -> Result<Vec<Found>, String> {
    let mut found = Vec::new();
    let walked = walk(folder, place.to_string(), outputs, &mut found);
    walked.map_err(|error| cannot("read", &folder.join(place), error))?;
    found.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn walk(
    folder: &Path,
    path: String,
    outputs: &[PathBuf],
    found: &mut Vec<Found>,
) -> io::Result<()> {
    let full = folder.join(&path);
    // A link may lead nowhere, and then there is no file for the compiler either.
    let Some(status) = if_there(fs::metadata(&full))? else {
        return Ok(());
    };
    if status.is_dir() {
        // The outputs are given by other paths than these, which may have links in them.
        if outputs.contains(&full.canonicalize()?) {
            return Ok(());
        }
        for entry in fs::read_dir(&full)? {
            // No source can name a file whose name isn't UTF-8.
            if let Ok(name) = entry?.file_name().into_string() {
                walk(folder, format!("{path}/{name}"), outputs, found)?;
            }
        }
    }
    found.push(Found { path, status });
    Ok(())
}
