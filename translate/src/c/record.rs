//! What a crate's file says of each function at the border with C.
//!
//! The compiler puts a record of such a function into the crate's MIR, as a constant of bytes. Its format is
//! `Crossing` in `compiler/backend/abi/ffi/foreign/src/crossing.rt`.

use crate::file::{checked_to_the_end, list, option, packed, text};
use crate::mir::{self, Constant, Constants, Function, ItemId, Pack, Reader, Static, Ty};
use std::collections::HashMap;

/// How a function is at the border.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// It calls a function of C.
    Import,
    /// It calls a function that is written in Rust, through one that is called as C's are.
    ShimImport,
    /// It calls its first argument.
    CallOfPointer,
    /// C calls it.
    Entry,
    /// C calls it when a thread ends.
    ThreadEnd,
}

/// The record of a function.
pub struct Crossing {
    pub role: Role,
    /// The name that C knows it by.
    pub symbol: Option<String>,
    /// The function without its body.
    pub header: Function,
    /// Whether each parameter is a slice, of which C has the address and the length.
    pub slices: Vec<bool>,
}

impl Crossing {
    /// Reads the record of the function with this path.
    fn read(bytes: &[u8], path: &str) -> mir::Result<Self> {
        let mut whole = Reader::new(bytes);
        whole.fixed_u64()?; // The function, by which the record was found.
        let mut r = checked_to_the_end(&mut whole, "record")?;
        let name = text(&mut r)?;
        if name != path {
            return r.bad(format!("it is that of `{name}`"));
        }
        let role = match r.byte()? {
            0 => Role::Import,
            1 => Role::ShimImport,
            2 => Role::CallOfPointer,
            3 => Role::Entry,
            4 => Role::ThreadEnd,
            other => return r.bad(format!("there is no role {other}")),
        };
        let crossing = Crossing {
            role,
            symbol: option(&mut r, text)?,
            header: packed(&mut r)?,
            slices: list(&mut r, bool::read)?,
        };
        r.end()?;
        if crossing.slices.len() != crossing.header.parameters.len() {
            return r.bad("it doesn't say of each parameter whether it is a slice");
        }
        if matches!(role, Role::Import | Role::ShimImport) && crossing.symbol.is_none() {
            return r.bad("it doesn't name the function that is called");
        }
        Ok(crossing)
    }
}

/// The function that a static is the record of, by their two ids, and the bytes of the record. The id of the static is made of the
/// function's.
pub fn recorded(id: ItemId, found: &Static) -> Option<(ItemId, &[u8])> {
    let Constant::Aggregate(_, 0, Constants::Bytes(bytes)) = &found.initial else {
        return None;
    };
    let function = ItemId(u64::from_le_bytes(*bytes.first_chunk()?));
    (function.child("extern-crossing") == id).then_some((function, bytes))
}

/// The id by which the body of the function with this path calls C.
pub fn adapter_of(path: &str) -> ItemId {
    ItemId::root("extern").child(&format!("{path}::adapter"))
}

/// The records of a program.
#[derive(Default)]
pub struct Border {
    /// The record of each function at the border.
    functions: HashMap<ItemId, Crossing>,
    /// The function that calls C by each id.
    adapters: HashMap<ItemId, ItemId>,
}

impl Border {
    /// Finds the records among a program's statics. This gets the path of each function that the program has. A
    /// constant that is like the record of any other function is no record. Fails with all that are damaged, also if
    /// nothing in the program calls their functions, since only the record says whether C does.
    pub fn new<'a>(
        statics: impl Iterator<Item = (ItemId, &'a Static)>,
        path_of: impl Fn(ItemId) -> Option<&'a str>,
    ) -> Result<Self, Vec<String>> {
        let (mut border, mut problems) = (Border::default(), Vec::new());
        for (id, found) in statics {
            if let Some((function, bytes)) = recorded(id, found)
                && let Some(path) = path_of(function)
            {
                match Crossing::read(bytes, path) {
                    Ok(crossing) => {
                        border.functions.insert(function, crossing);
                        border.adapters.insert(adapter_of(path), function);
                    }
                    Err(bad) => problems.push(format!(
                        "in `{path}`: the record of how it crosses to C is damaged: {}, at byte {}",
                        bad.0, bad.1
                    )),
                }
            }
        }
        if problems.is_empty() {
            return Ok(border);
        }
        // The statics come in another order each time.
        problems.sort();
        Err(problems)
    }

    /// Whether the program neither calls a function of C nor has one that C calls. A pointer of C's can then only be to one of the
    /// program's own functions. Whoever calls that and the function itself pass values in one way, whatever the rules of C are.
    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// The record of a function, if it is at the border.
    pub fn of(&self, function: ItemId) -> Option<&Crossing> {
        self.functions.get(&function)
    }

    /// The record of the function that calls C by this id.
    pub fn called(&self, adapter: ItemId) -> Option<&Crossing> {
        self.of(*self.adapters.get(&adapter)?)
    }

    /// The functions that C can call by names of their own, with those.
    pub fn exports(&self) -> impl Iterator<Item = (ItemId, &str)> {
        let named = |id: &ItemId| Some((*id, self.export(*id)?));
        self.functions.keys().filter_map(named)
    }

    /// The name that C can call a function by, if it has one of its own.
    pub fn export(&self, function: ItemId) -> Option<&str> {
        let crossing = self.of(function)?;
        let name = crossing.symbol.as_deref();
        name.filter(|_| crossing.role == Role::Entry)
    }

    /// The function that drops the thread locals of the thread that calls it, if the program has that of the library.
    pub fn thread_end(&self) -> Option<ItemId> {
        let ends = self
            .functions
            .iter()
            .filter(|(_, it)| it.role == Role::ThreadEnd);
        ends.map(|(id, _)| *id).min_by_key(|id| id.0)
    }
}

/// The function that a constant stands for as a pointer of C's. The compiler makes such a constant of a unit and an
/// ordinary pointer. Source can't make another ordinary pointer to a function that C calls or that is C's.
pub fn pointed(found: &Static) -> Option<ItemId> {
    let Constant::Aggregate(_, 0, Constants::Each(parts)) = &found.initial else {
        return None;
    };
    match &parts[..] {
        [
            Constant::Scalar(Ty::Unit, _),
            Constant::Function(id, arguments),
        ] => arguments.is_empty().then_some(*id),
        _ => None,
    }
}
