//! What LLVM is told of the pointers that the source has as references: that nothing else is used to access what they
//! point to while the function runs, and that it can be read.
//!
//! No line of the official semantics says so, unlike what `facts.rs` has. The promises are those of rule 5 in `RULES.md`,
//! which the borrow checker keeps in code without `unsafe`, and which the unsafe code of the standard library keeps where it
//! calls such code (`translate/REFERENCES.md`). MIR has one type for all pointers, so what is known here comes from another
//! file than the MIR (`file/references.rs`). Whatever is missing or doesn't fit only leaves LLVM without the promise.

use crate::file::references::{Borrowing, Passing, References};
use crate::file::{Bodies, Defined};
use crate::mir::{Entry, ItemId, TypeDefinition};
use crate::types::{C, Known, Node, Parts, Types};

/// What is known of the memory that a parameter points to until the function returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Borrowed {
    /// Whether nothing changes it either. If not, the function may, but only through this pointer.
    is_shared: bool,
    /// How many bytes of it can be read, if that is known.
    size: Option<u64>,
    align: u64,
}

impl Borrowed {
    /// The attributes of the pointer, after those that it has as a value.
    pub(crate) fn words(self) -> String {
        let mut out = String::from(" noalias");
        if self.is_shared {
            out += " readonly";
        }
        if let Some(size) = self.size {
            out += &format!(" dereferenceable({size})");
        }
        out + &format!(" align {}", self.align)
    }
}

/// Gives each crate what was written beside its bodies, unless the crate has `unsafe`. Such code may break the promise of a
/// reference with no fault in MIR, so its crate gets nothing. What is for other bodies than these isn't used.
pub(crate) fn give(crates: &mut [Bodies], references: Vec<References>) {
    for found in references {
        let is_own = |it: &&mut Bodies| {
            it.compiler == found.compiler && it.checksum == found.of_items && !found.has_unsafe
        };
        if let Some(own) = crates.iter_mut().find(is_own) {
            own.borrowing = found.functions;
        }
    }
}

impl Types<'_> {
    /// For each parameter of a function with these generic arguments, what is known of the memory that it points to.
    pub(crate) fn borrowed(&self, of: &Defined, arguments: &[C]) -> Vec<Option<Borrowed>> {
        let Some(function) = &of.function else {
            return Vec::new();
        };
        let count = function.parameters.len();
        let Some(found) = self.program.borrowing.get(&of.id).copied() else {
            return vec![None; count];
        };
        let fits = found.passing.len() == count
            && found.pointees.parameters.len() == count
            && found.pointees.generics.parameter_count == function.generics.parameter_count
            // What a coroutine borrows, it has in its frame.
            && matches!(function.entry, Entry::Start);
        if !fits {
            return vec![None; count];
        }
        // A type without a layout is one that no reference points to, or the function aborts before it uses that.
        let one = |index| self.borrowed_by(found, arguments, index).unwrap_or(None);
        (0..count).map(one).collect()
    }

    fn borrowed_by(
        &self,
        found: &Borrowing,
        arguments: &[C],
        index: usize,
    ) -> Known<Option<Borrowed>> {
        let (is_shared, is_slice) = match found.passing[index] {
            Passing::Other => return Ok(None),
            Passing::Unique => (false, false),
            Passing::Shared => (true, false),
            Passing::UniqueSlice => (false, true),
            Passing::SharedSlice => (true, true),
        };
        let env = self.env(&found.pointees.generics, arguments)?;
        let pointee = self.resolve(&env, found.pointees.parameters[index])?;
        let layout = self.layout(pointee)?;
        if layout.size == 0 || !layout.inhabited || self.may_change_unseen(pointee)? {
            return Ok(None);
        }
        Ok(Some(Borrowed {
            is_shared,
            size: (!is_slice).then_some(layout.size),
            align: layout.align,
        }))
    }

    /// Whether some bytes of a type's values may be read or written through other pointers than a reference to the value, even
    /// while that is used. Such are those in an `UnsafeCell`, those of a coroutine's frame, which holds references to itself,
    /// and those of the types that `is_marked_by_name` knows. What the value only points to doesn't count.
    fn may_change_unseen(&self, c: C) -> Known<bool> {
        if let Some(known) = self.changing.borrow().get(&c) {
            return Ok(*known);
        }
        let any = |types: &mut dyn Iterator<Item = C>| -> Known<bool> {
            for ty in types {
                if self.may_change_unseen(ty)? {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        let found = match self.node(c) {
            Node::Scalar(_) | Node::Const(_) | Node::Witness(..) => false,
            Node::Array(inner, _) | Node::Simd(inner, _) | Node::Uninit(inner) => {
                any(&mut [*inner].into_iter())?
            }
            Node::Instance(id, _) => {
                // Only an `UnsafeCell` and the frame of a coroutine hide the values that their bytes never have.
                let hides = |it: &&TypeDefinition| it.hides_niche;
                let is_marked =
                    is_marked_by_name(*id) || self.program.types.get(id).is_some_and(hides);
                let fields = match &self.layout(c)?.parts {
                    Parts::Variants(variants) => variants.as_slice(),
                    Parts::None | Parts::Elements(..) => &[],
                };
                is_marked || any(&mut fields.iter().flatten().map(|(_, ty)| *ty))?
            }
        };
        self.changing.borrow_mut().insert(c, found);
        Ok(found)
    }
}

/// Whether this is one of two types whose definitions don't say that others may use their bytes. A value with a `PhantomPinned`
/// has to stay where it is, since others may point into it. The `Handle` in a `Waker` has the bytes of a task as an address that
/// may be uninitialized. The task can be any value of that size, so it can have an `UnsafeCell` that the type of the handle hides.
fn is_marked_by_name(id: ItemId) -> bool {
    let core = ItemId::root("core");
    let pinned = core.child("marker").child("PhantomPinned");
    let handle = core.child("task").child("handle").child("Handle");
    id == pinned || id == handle
}
