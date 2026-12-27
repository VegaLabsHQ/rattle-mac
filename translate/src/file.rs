// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! A crate's `.bodies` file.
//!
//! In order, it has a line that says what it is, the versions of what it was made from, the deepest
//! nesting of types that its MIR is for, its items, and a directory that finds single items. Each of these
//! parts has a checksum. This container has numbers of a fixed width where packed MIR has short ones,
//! except in counts.

pub mod program;
pub mod references;
pub mod verdict;

use crate::mir::{Bad, Declaration, Function, ItemId, Pack, Reader, Result};
use references::Borrowing;

/// A function, which may be one of another crate's.
pub struct Defined {
    pub id: ItemId,
    pub name: String,
    /// The function without its body.
    pub header: Option<Function>,
    pub function: Option<Function>,
    pub inline: bool,
    pub insistent: bool,
    pub cold: bool,
}

/// Any other item.
pub struct Declared {
    pub id: ItemId,
    pub name: String,
    pub declaration: Declaration,
}

/// The name and hash of a crate, or of what another gets from it.
pub type Version = (String, u64);

/// What a crate's file was made from.
pub struct Versions {
    /// The crate itself. The first has its name.
    pub own: Vec<Version>,
    /// What it used of other crates.
    pub used: Vec<Version>,
}

/// What a crate's file has.
pub struct Bodies {
    /// The hash of the source of the compiler that wrote it.
    pub compiler: String,
    pub versions: Versions,
    /// How deeply types can nest by value, and how long a chain of associated types can be.
    pub max_type_depth: u32,
    pub functions: Vec<Defined>,
    pub declarations: Vec<Declared>,
    pub roots: Vec<ItemId>,
    /// The functions that are imported from C.
    pub foreign: Vec<String>,
    /// Functions of other crates that this one uses.
    pub linked: Vec<Defined>,
    /// The checksum of all these items, which only this file has.
    pub checksum: u64,
    /// The functions that take references whose promises hold (`src/references.rs`). This file never says it.
    pub borrowing: Vec<Borrowing>,
}

const CHECKSUM_BYTES: usize = 8;

/// The directory's length and its length with its pages, each with a checksum.
const FOOTER_BYTES: usize = 2 * (4 + CHECKSUM_BYTES);

/// Reads the file of a crate.
pub fn read(file: &[u8]) -> Result<Bodies> {
    if program::is_program(file) {
        return Reader::new(file)
            .bad("this is a whole program, and no crate's file. `translate programs` takes it");
    }
    if !file.starts_with(b"rattle ") {
        return verdict::read(file);
    }

    let mut r = Reader::new(file);
    let (compiler, kind) = first_line(&mut r)?;
    if kind != "bodies" {
        return r.bad(format!(
            "this is a file of the kind `{kind}`, and not `bodies`"
        ));
    }
    let Ok(versions) = usize::try_from(r.fixed_u64()?) else {
        return r.bad("the versions are too long");
    };
    let mut versions = checked_to_the_end(&mut r.part(versions)?, "versions")?;
    let version = |r: &mut Reader| Ok((text(r)?, r.fixed_u64()?));
    let (own, used) = (list(&mut versions, version)?, list(&mut versions, version)?);
    versions.end()?;
    let max_type_depth = checked(&mut r, 4, "limit on types")?.fixed_u32()?;

    let Some(before_footer) = r.rest().len().checked_sub(FOOTER_BYTES) else {
        return r.bad("the end of the file is missing");
    };
    let mut footer = Reader::new(r.rest());
    footer.take(before_footer)?;
    let mut lengths = [0; 2];
    for length in &mut lengths {
        *length = checked(&mut footer, 4, "directory's length")?.fixed_u32()? as usize;
    }
    let [directory, with_pages] = lengths;
    let Some(items) = before_footer.checked_sub(with_pages + CHECKSUM_BYTES) else {
        return r.bad("the directory is longer than the file");
    };
    let mut items = checked(&mut r, items, "items")?;
    let checksum = checksum(items.rest());
    if directory > 0 {
        // Nothing here looks items up in it. A file with a damaged one is still a damaged file.
        let Some(pages) = with_pages.checked_sub(directory) else {
            return r.bad("the directory is longer than itself with its pages");
        };
        r.take(pages)?;
        checked(
            &mut r,
            directory.saturating_sub(CHECKSUM_BYTES),
            "directory",
        )?;
    }

    let all = read_contents(&mut items, defined, declared)?;
    items.end()?;
    Ok(Bodies {
        compiler,
        versions: Versions { own, used },
        max_type_depth,
        functions: all.functions,
        declarations: all.declarations,
        roots: all.roots,
        foreign: all.foreign,
        linked: all.linked,
        checksum,
        borrowing: Vec::new(),
    })
}

/// What a crate has, with its functions as `F` and its other items as `D`.
struct Contents<F, D> {
    functions: Vec<F>,
    declarations: Vec<D>,
    roots: Vec<ItemId>,
    foreign: Vec<String>,
    linked: Vec<F>,
}

fn read_contents<'a, F, D>(
    r: &mut Reader<'a>,
    function: impl Fn(&mut Reader<'a>) -> Result<F>,
    declaration: impl Fn(&mut Reader<'a>) -> Result<D>,
) -> Result<Contents<F, D>> {
    Ok(Contents {
        functions: list(r, &function)?,
        declarations: list(r, declaration)?,
        roots: list(r, ItemId::read)?,
        foreign: list(r, text)?,
        linked: list(r, function)?,
    })
}

/// Whether a file is one that `references::read` takes.
pub fn is_references(file: &[u8]) -> bool {
    matches!(first_line(&mut Reader::new(file)), Ok((_, kind)) if kind == references::KIND)
}

/// Reads the line `rattle COMPILER KIND`, and gives the compiler and the kind.
fn first_line(r: &mut Reader) -> Result<(String, String)> {
    let length = r.rest().iter().position(|byte| *byte == b'\n');
    let line = r.part(length.unwrap_or(0))?.text()?;
    let mut words = line.split(' ').skip(1);
    let (Some(compiler), Some(kind), None) = (words.next(), words.next(), words.next()) else {
        return r.bad("the first line isn't `rattle COMPILER KIND`");
    };
    let found = (compiler.to_string(), kind.to_string());
    r.take(1)?;
    Ok(found)
}

/// Takes this many bytes, and the checksum of them that follows.
fn checked<'a>(r: &mut Reader<'a>, count: usize, what: &str) -> Result<Reader<'a>> {
    let bytes = r.part(count)?;
    if checksum(bytes.rest()) != r.fixed_u64()? {
        return r.bad(format!(
            "the {what} of the file changed since it was written"
        ));
    }
    Ok(bytes)
}

/// Takes all that is left, which ends with the checksum of the rest.
pub(crate) fn checked_to_the_end<'a>(r: &mut Reader<'a>, what: &str) -> Result<Reader<'a>> {
    let contents = r.rest().len().saturating_sub(CHECKSUM_BYTES);
    checked(r, contents, what)
}

/// The hash that ends each part of a file. It is `hash` in `compiler/encoding/src/checksum.rt`.
pub fn checksum(bytes: &[u8]) -> u64 {
    const FOR_WORD: u64 = 0xd6b1_4c93_7e25_a8f7;
    const FOR_STATE: u64 = 0x8f3a_d52c_69e4_1b7d;
    const BLOCK_BYTES: usize = 32;

    let mix = |state: u64, word: u64| {
        (state ^ word.wrapping_mul(FOR_WORD))
            .rotate_left(29)
            .wrapping_mul(FOR_STATE)
    };
    let mut lanes = [FOR_STATE; 4];
    let (blocks, rest) = bytes.as_chunks::<BLOCK_BYTES>();
    let mut last = [0; BLOCK_BYTES];
    last[..rest.len()].copy_from_slice(rest);
    for block in blocks.iter().chain([&last]) {
        for (lane, word) in lanes.iter_mut().zip(block.as_chunks::<8>().0) {
            *lane = mix(*lane, u64::from_le_bytes(*word));
        }
    }
    lanes.into_iter().fold(bytes.len() as u64, mix)
}

pub(crate) fn text(r: &mut Reader) -> Result<String> {
    let count = u32::read(r)?;
    r.part(count as usize)?.text()
}

pub(crate) fn list<'a, T>(
    r: &mut Reader<'a>,
    each: impl Fn(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let count = u32::read(r)?;
    (0..count).map(|_| each(r)).collect()
}

pub(crate) fn option<'a, T>(
    r: &mut Reader<'a>,
    each: impl Fn(&mut Reader<'a>) -> Result<T>,
) -> Result<Option<T>> {
    Ok(if bool::read(r)? { Some(each(r)?) } else { None })
}

/// Packed MIR, which has to fill its own byte string exactly.
pub(crate) fn packed<T: Pack>(r: &mut Reader) -> Result<T> {
    unpack(r.counted()?)
}

/// Reads packed MIR, which has to fill its own byte string exactly.
fn unpack<T: Pack>(mut packed: Reader) -> Result<T> {
    let value = T::read(&mut packed)?;
    packed.end()?;
    Ok(value)
}

/// Says which item it is that is bad.
fn in_item(name: &str) -> impl Fn(Bad) -> Bad {
    move |bad| Bad(format!("in `{name}`: {}", bad.0), bad.1)
}

/// An item as a file has it, with its MIR still packed.
struct Item<'a> {
    id: ItemId,
    name: String,
    packed: Reader<'a>,
}

fn item<'a>(r: &mut Reader<'a>) -> Result<Item<'a>> {
    let (id, name) = (ItemId::read(r)?, text(r)?);
    let packed = r.counted().map_err(in_item(&name))?;
    Ok(Item { id, name, packed })
}

/// A function of a crate as a file has it, with its MIR still packed.
struct Stored<'a> {
    id: ItemId,
    name: String,
    header: Option<Reader<'a>>,
    /// The function with its body, and whether it is `inline`, insists on that or on the opposite, and is `cold`.
    source: Option<(Reader<'a>, [bool; 3])>,
}

fn stored<'a>(r: &mut Reader<'a>) -> Result<Stored<'a>> {
    let (id, name) = (ItemId::read(r)?, text(r)?);
    let header = option(r, Reader::counted).map_err(in_item(&name))?;
    let source = option(r, |r| {
        let function = r.counted()?;
        let hints = [bool::read(r)?, bool::read(r)?, bool::read(r)?];
        option(r, Reader::fixed_u32)?; // How large it is.
        r.fixed_u32()?; // How deeply its loops nest.
        r.counted()?; // What it refers to.
        Ok((function, hints))
    });
    Ok(Stored {
        source: source.map_err(in_item(&name))?,
        id,
        name,
        header,
    })
}

fn defined(r: &mut Reader) -> Result<Defined> {
    let it = stored(r)?;
    let header = it.header.map(unpack).transpose();
    let (function, hints) = it.source.unzip();
    let function = function.map(unpack).transpose();
    let [inline, insistent, cold] = hints.unwrap_or_default();
    Ok(Defined {
        id: it.id,
        header: header.map_err(in_item(&it.name))?,
        function: function.map_err(in_item(&it.name))?,
        name: it.name,
        inline,
        insistent,
        cold,
    })
}

fn declared(r: &mut Reader) -> Result<Declared> {
    let it = item(r)?;
    Ok(Declared {
        id: it.id,
        declaration: unpack(it.packed).map_err(in_item(&it.name))?,
        name: it.name,
    })
}
