//! A whole program whose functions and declarations are only bytes, as the test programs of the judge are.
//!
//! `judge/mir/official.patch` has the official generator of random programs write these. After eight bytes that say
//! what it is, a file has the program's functions, and then its declarations. Each of the two lists starts with how
//! many there are. An item is its id, the length of its packed MIR, and that MIR. All numbers have a fixed width.
//!
//! `judge/vectors/units.patch` has other official tests write programs of whole crates, which need more. Before the two
//! lists there is the id of `main`, and in an item the length of its path and that path are after the id.

use super::{Bodies, Declared, Defined, Versions, in_item, packed};
use crate::mir::{ItemId, Pack, Reader, Result};

/// What a file starts with whose items have only ids.
pub const MAGIC: &[u8] = b"VRTMIR01";

/// What a file starts with that has the paths of its items. The record of how a function crosses to C has its path.
pub const MAGIC_WITH_PATHS: &[u8] = b"VRTMIR02";

/// The function that a program without paths starts with. This is `Fixed::Main` in
/// `compiler/backend/codegen/baseline/tests/programs/src/program.rt`.
pub const MAIN: ItemId = ItemId(1 << 10);

/// The name of the only crate.
pub(crate) const CRATE: &str = "program";

/// How deeply types can nest. No file says it. The generator runs its programs with the default, which is
/// `DEFAULT_TYPE_DEPTH` in `compiler/limits/src/lib.rt`.
const MAX_TYPE_DEPTH: u32 = 128;

/// Whether a file is a whole program, and no crate's file.
pub(crate) fn is_program(file: &[u8]) -> bool {
    file.starts_with(MAGIC) || file.starts_with(MAGIC_WITH_PATHS)
}

/// Reads such a file. Its only root is `main`. An item without a path is named by its id, as `x64_fuzz SEED` prints it.
pub fn read(file: &[u8]) -> Result<Bodies> {
    let mut r = Reader::new(file);
    let magic = r.take(MAGIC.len())?;
    let has_paths = magic == MAGIC_WITH_PATHS;
    if !has_paths && magic != MAGIC {
        return r.bad("the file isn't a whole program");
    }
    let main = if has_paths {
        ItemId::read(&mut r)?
    } else {
        MAIN
    };
    let functions = items(&mut r, has_paths, |id, name, function| Defined {
        id,
        name,
        header: None,
        function: Some(function),
        inline: false,
        insistent: false,
        cold: false,
    })?;
    let declarations = items(&mut r, has_paths, |id, name, declaration| Declared {
        id,
        name,
        declaration,
    })?;
    r.end()?;
    Ok(Bodies {
        compiler: String::new(),
        versions: Versions {
            own: vec![(CRATE.into(), 0)],
            used: Vec::new(),
        },
        max_type_depth: MAX_TYPE_DEPTH,
        functions,
        declarations,
        roots: vec![main],
        foreign: Vec::new(),
        linked: Vec::new(),
        checksum: 0,
        borrowing: Vec::new(),
    })
}

fn items<T: Pack, Item>(
    r: &mut Reader,
    has_paths: bool,
    make: impl Fn(ItemId, String, T) -> Item,
) -> Result<Vec<Item>> {
    let count = r.fixed_u32()?;
    let item = |_| {
        let id = ItemId::read(r)?;
        let name = if has_paths {
            r.counted()?.text()?
        } else {
            id.0.to_string()
        };
        let value = packed(r).map_err(in_item(&name))?;
        Ok(make(id, name, value))
    };
    (0..count).map(item).collect()
}
