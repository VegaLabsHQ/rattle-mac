//! What a crate's `.bodies` file leaves out of its functions: which parameters the source has as references, and to what.
//!
//! The step `bodies` writes this file beside the other if it is given `--references-output`, which is an option of
//! `patches/0003-references-beside-bodies.patch`. After the line that says what it is, it has the checksum of the items of the
//! `.bodies` file, and whether the crate has the word `unsafe`. Then comes a list of functions. Each of these two parts ends with
//! its own checksum. A function has its id, a byte for each parameter, and packed MIR with the generic parameters of the
//! function, whose own parameters are what the references point to.

use super::{CHECKSUM_BYTES, checked, checked_to_the_end, first_line, list, packed};
use crate::mir::{Function, ItemId, Pack, Reader, Result};

/// The name of this kind of file, in its first line.
pub const KIND: &str = "references";

/// How the source has a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passing {
    /// In any other way than these.
    Other,
    /// `&mut T`
    Unique,
    /// `&T`
    Shared,
    /// `&mut [T]`
    UniqueSlice,
    /// `&[T]` or `&str`
    SharedSlice,
}

/// A function of which a parameter is a reference.
pub struct Borrowing {
    pub id: ItemId,
    /// One for each parameter.
    pub passing: Vec<Passing>,
    /// It has no body. Its parameters are what those of the function point to.
    pub pointees: Function,
}

/// What such a file has.
pub struct References {
    /// The hash of the source of the compiler that wrote it.
    pub compiler: String,
    /// The checksum of the items in the `.bodies` file that it is for.
    pub of_items: u64,
    /// Whether the word `unsafe` is anywhere in the crate, or in what macros wrote there.
    pub has_unsafe: bool,
    pub functions: Vec<Borrowing>,
}

/// Reads such a file.
pub fn read(file: &[u8]) -> Result<References> {
    let mut r = Reader::new(file);
    let (compiler, kind) = first_line(&mut r)?;
    if kind != KIND {
        return r.bad(format!(
            "this is a file of the kind `{kind}`, and not `{KIND}`"
        ));
    }
    let mut start = checked(&mut r, CHECKSUM_BYTES + 1, "first part")?;
    let (of_items, has_unsafe) = (start.fixed_u64()?, bool::read(&mut start)?);
    let mut functions = checked_to_the_end(&mut r, "list of functions")?;
    let all = list(&mut functions, borrowing)?;
    functions.end()?;
    Ok(References {
        compiler,
        of_items,
        has_unsafe,
        functions: all,
    })
}

fn borrowing(r: &mut Reader) -> Result<Borrowing> {
    let id = ItemId::read(r)?;
    let mut bytes = r.counted()?;
    let mut passing = Vec::new();
    while !bytes.rest().is_empty() {
        passing.push(match bytes.byte()? {
            0 => Passing::Other,
            1 => Passing::Unique,
            2 => Passing::Shared,
            3 => Passing::UniqueSlice,
            4 => Passing::SharedSlice,
            other => return bytes.bad(format!("no parameter is passed in the way {other}")),
        });
    }
    Ok(Borrowing {
        id,
        passing,
        pointees: packed(r)?,
    })
}
