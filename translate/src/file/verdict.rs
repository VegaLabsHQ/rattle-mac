//! A whole program that the `verdict` step has checked. Its file has no line that says what it is.
//!
//! `to_bytes` in `compiler/cli/src/mir_file.rt` writes it. In order, it has the deepest nesting of types that the verdict is for,
//! the id of `main`, the MIR of each crate, and hints: what the `.bodies` files have that the step was given. The last bytes
//! are the checksum of all before them. No theorem covers the hints. All that is taken of them to translate the program is what
//! guides the optimizer.

use super::{
    Bodies, CHECKSUM_BYTES, Contents, Declared, Defined, Item, Stored, Versions,
    checked_to_the_end, checksum, in_item, item, list, read_contents, stored, unpack,
};
use crate::c::record;
use crate::mir::{Declaration, ItemId, Pack, Reader, Result};
use std::collections::HashMap;

/// The most bytes of hints. The library has some ten million, and a file that says it has more zeros than this is wrong.
const MOST_HINTS: usize = 1 << 30;

/// The parts of a file, with the MIR still packed.
struct Parts<'a> {
    max_type_depth: u32,
    main: ItemId,
    functions: Vec<Item<'a>>,
    declarations: Vec<Item<'a>>,
    /// The hints, in a format of their own
    hints: Vec<u8>,
}

/// How the items of a program that was checked compare with those that an ordinary build makes of the same sources.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    /// How many items have the same MIR in both
    pub same: usize,
    /// The names of those that have other MIR in the build
    pub different: Vec<String>,
    /// The names of those that the build doesn't have
    pub missing: Vec<String>,
}

/// Reads the file of a program. The crates are put together to one, which has the name of the crate with `main`.
pub fn read(file: &[u8]) -> Result<Bodies> {
    let parts = open(file)?;
    let mut marks = HashMap::new();
    for own in hints(&parts.hints)? {
        let marked = own.functions.into_iter().filter_map(|it| {
            let (_, marks) = it.source?;
            Some((it.id, marks))
        });
        marks.extend(marked);
    }

    let function = |it: Item| {
        let [inline, insistent, cold] = marks.get(&it.id).copied().unwrap_or_default();
        Ok(Defined {
            id: it.id,
            header: None,
            function: Some(unpack(it.packed).map_err(in_item(&it.name))?),
            name: it.name,
            inline,
            insistent,
            cold,
        })
    };
    let main = parts.main;
    let name = parts.functions.iter().find(|it| it.id == main);
    let name = name.and_then(|it| it.name.strip_suffix("::main"));
    let Some(name) = name.filter(|name| ItemId::root(name).child("main") == main) else {
        return Reader::new(file).bad(format!(
            "the verdict is for {main:?}, which is no crate's `main`"
        ));
    };
    Ok(Bodies {
        compiler: String::new(),
        versions: Versions {
            own: vec![(name.to_string(), 0)],
            used: Vec::new(),
        },
        max_type_depth: parts.max_type_depth,
        functions: parts
            .functions
            .into_iter()
            .map(function)
            .collect::<Result<_>>()?,
        declarations: parts
            .declarations
            .into_iter()
            .map(declared)
            .collect::<Result<_>>()?,
        roots: vec![main],
        // What an import is called by is in the MIR.
        foreign: Vec::new(),
        linked: Vec::new(),
        checksum: 0,
        borrowing: Vec::new(),
    })
}

fn declared(it: Item) -> Result<Declared> {
    Ok(Declared {
        id: it.id,
        declaration: unpack(it.packed).map_err(in_item(&it.name))?,
        name: it.name,
    })
}

/// The names of those functions of the program that the file has records of, which say how each crosses to C. The compiler adds one
/// for each foreign function whose contract the verdict takes as an axiom. The theorems have none, so any other is a static that
/// the source has made to look like one, and nothing was proved or assumed of the call that it would give. Nothing in the file
/// tells them apart. So who takes the verdict for a proof has to compare these with its axioms.
pub fn crossings(file: &[u8]) -> Result<Vec<String>> {
    let parts = open(file)?;
    let names: HashMap<_, _> = parts.functions.iter().map(|it| (it.id, &it.name)).collect();
    let mut found = Vec::new();
    for it in parts.declarations {
        let it = declared(it)?;
        if let Declaration::Static(own) = &it.declaration
            && let Some((function, _)) = record::recorded(it.id, own)
            && let Some(name) = names.get(&function)
        {
            found.push(name.to_string());
        }
    }
    Ok(found)
}

/// Compares the MIR that was checked, byte for byte, with that of the build whose `.bodies` files the hints are from.
pub fn compare(file: &[u8]) -> Result<Comparison> {
    let parts = open(file)?;
    let (mut functions, mut declarations) = (HashMap::new(), HashMap::new());
    for own in hints(&parts.hints)? {
        let of_build = own.functions.into_iter();
        functions.extend(of_build.filter_map(|it| Some((it.id, it.source?.0.rest()))));
        let of_build = own.declarations.into_iter();
        declarations.extend(of_build.map(|it| (it.id, it.packed.rest())));
    }
    let mut found = Comparison::default();
    for (checked, built) in [
        (parts.functions, functions),
        (parts.declarations, declarations),
    ] {
        for it in checked {
            match built.get(&it.id) {
                Some(packed) if *packed == it.packed.rest() => found.same += 1,
                Some(_) => found.different.push(it.name),
                None => found.missing.push(it.name),
            }
        }
    }
    Ok(found)
}

fn open(file: &[u8]) -> Result<Parts<'_>> {
    let mut whole = Reader::new(file);
    let mut r = whole.part(file.len().saturating_sub(CHECKSUM_BYTES))?;
    // Nothing else tells what this file is.
    if whole.fixed_u64().ok() != Some(checksum(r.rest())) {
        return Reader::new(file).bad(
            "the file doesn't start with `rattle`, so it is no crate's, and it doesn't end with the checksum that a \
             program has which `verdict` checked. If it is one, it changed since it was written",
        );
    }
    let mut parts = Parts {
        max_type_depth: r.fixed_u32()?,
        main: ItemId::read(&mut r)?,
        functions: Vec::new(),
        declarations: Vec::new(),
        hints: Vec::new(),
    };
    for (functions, declarations) in list(&mut r, |r| Ok((list(r, item)?, list(r, item)?)))? {
        parts.functions.extend(functions);
        parts.declarations.extend(declarations);
    }
    parts.hints = joined(&mut r)?;
    r.end()?;
    Ok(parts)
}

/// Joins the runs of a `Rope`. After its bytes, each has zeros that are only counted.
fn joined(r: &mut Reader) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for _ in 0..u32::read(r)? {
        let Ok(length) = usize::try_from(r.fixed_u64()?) else {
            return r.bad("a run of the hints is too long");
        };
        bytes.extend_from_slice(r.take(length)?);
        let zeros = usize::try_from(r.fixed_u64()?).ok();
        let length = zeros.and_then(|zeros| bytes.len().checked_add(zeros));
        let Some(length) = length.filter(|length| *length <= MOST_HINTS) else {
            return r.bad(format!(
                "the file has more than {MOST_HINTS} bytes of hints"
            ));
        };
        bytes.resize(length, 0);
    }
    Ok(bytes)
}

/// Reads the hints, which are what `.bodies` files have, one after the other.
fn hints(bytes: &[u8]) -> Result<Vec<Contents<Stored<'_>, Item<'_>>>> {
    let mut whole = Reader::new(bytes);
    let mut r = checked_to_the_end(&mut whole, "hints")?;
    let all = list(&mut r, |r| read_contents(r, stored, item))?;
    r.end()?;
    Ok(all)
}
