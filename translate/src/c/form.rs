//! How C passes the values of a type on Apple's ARM64.
//!
//! LLVM chooses the registers and the places on the stack, from the types and attributes of the arguments. So
//! these have to be those that Apple's clang gives the same declaration in C, which is `AArch64ABIInfo` in
//! `clang/lib/CodeGen/Targets/AArch64.cpp`.

use crate::arith::ll;
use crate::emit::{Unit, leaf_size};
use crate::mir::{Format, IntTy, ItemId, Ty};
use crate::target::CRules;
use crate::types::{C, Known, Node, Parts, refused};
use std::collections::HashSet;

/// How C passes the values of a type.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Form {
    /// It has no bytes, so C isn't told of it.
    Nothing,
    /// A number or a pointer. An enum with no fields is the number that it is held as.
    Scalar(Ty),
    /// A struct of this many floats and nothing else.
    Floats(Format, u64),
    /// Another struct of one or two pointers.
    Pointers(u64),
    /// Another of up to 16 bytes, in one or two words.
    Words(u64),
    /// Another of 16 bytes that are aligned to as many.
    Wide,
    /// The address of a copy, which is its receiver's. A result goes to an address that the caller chooses.
    Memory,
}

/// The type of one or more of these.
fn several(count: u64, ty: &str) -> String {
    format!("[{count} x {ty}]")
}

impl Form {
    /// The type of an argument that is passed this way, for the function that takes it and for each call. The two have to agree, or
    /// a call through a pointer means nothing to LLVM. Clang passes a `bool` as an `i1`, and this as its whole byte, which goes to the
    /// same place: LLVM believes that whoever gives an `i1` has cleared the other bits of the byte, even if no attribute says so.
    pub(crate) fn argument_type(self) -> Option<String> {
        Some(match self {
            Form::Nothing => return None,
            Form::Scalar(Ty::Bool) => "i8".into(),
            Form::Scalar(ty) => ll(ty),
            Form::Floats(format, count) => several(count, &ll(Ty::Float(format))),
            Form::Pointers(1) | Form::Memory => "ptr".into(),
            Form::Pointers(count) => several(count, "ptr"),
            Form::Words(1) => "i64".into(),
            Form::Words(count) => several(count, "i64"),
            Form::Wide => "i128".into(),
        })
    }

    /// The type of a result of this size. A small struct is a number of its own size.
    pub(crate) fn result_type(self, size: u64) -> String {
        match self {
            Form::Nothing | Form::Memory => "void".into(),
            Form::Scalar(Ty::Bool) => "i1".into(),
            Form::Words(1) => format!("i{}", size * 8),
            _ => self
                .argument_type()
                .expect("what is returned in registers has a type"),
        }
    }

    /// The attribute that says how a small number fills its register. On this platform its giver widens it to 32
    /// bits.
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Form::Scalar(Ty::Bool) => " zeroext",
            Form::Scalar(Ty::Int(int)) if int.width() < 32 => {
                if int.is_signed() {
                    " signext"
                } else {
                    " zeroext"
                }
            }
            _ => "",
        }
    }
}

impl Unit<'_> {
    /// How C passes the values of a type. Types that C doesn't have are passed as a struct of the same bytes.
    pub(crate) fn form(&self, c: C) -> Known<Form> {
        // All that crosses the border comes through here, also a result with no bytes.
        let is_known =
            self.target.c_rules == CRules::AppleArm64 || self.types.program.border.is_empty();
        if !is_known {
            return refused(format!(
                "calling C or being called by it isn't supported for `{}` yet, where C passes values by other rules",
                self.target.name
            ));
        }
        let layout = self.types.layout(c)?;
        if layout.size == 0 {
            return Ok(Form::Nothing);
        }
        if let Node::Scalar(ty) = *self.types.node(c) {
            return Ok(Form::Scalar(ty));
        }
        if let Some(int) = self.number_of_enum(c) {
            return Ok(Form::Scalar(Ty::Int(int)));
        }
        let leaves = self.leaves(c)?;
        // How many of a type there are, if there is nothing else in it.
        let only = |ty: &str| {
            let leaves = leaves.as_ref()?;
            let count = leaves.len() as u64;
            let is_all = leaves.iter().all(|leaf| leaf.ty == ty);
            (is_all && count * leaf_size(ty) == layout.size).then_some(count)
        };
        for format in [Format::Binary32, Format::Binary64] {
            if let Some(count) = only(&ll(Ty::Float(format)))
                && !self.has_empty_array(c)?
            {
                return Ok(Form::Floats(format, count));
            }
        }
        Ok(match layout.size {
            17.. => Form::Memory,
            _ if layout.align == 16 => Form::Wide,
            size => match only("ptr") {
                Some(count) => Form::Pointers(count),
                None => Form::Words(size.div_ceil(8)),
            },
        })
    }

    /// The integer that an enum is for C, if it has one and no fields.
    fn number_of_enum(&self, c: C) -> Option<IntTy> {
        let Node::Instance(id, _) = *self.types.node(c) else {
            return None;
        };
        let definition = self.types.program.types.get(&id)?;
        let has_fields = definition.variants.iter().any(|fields| !fields.is_empty());
        definition.repr.tag.filter(|_| !has_fields)
    }

    /// Whether an array with no elements is in a type. Clang doesn't take a struct with one for one of only floats,
    /// but looks past a struct that is empty itself.
    fn has_empty_array(&self, c: C) -> Known<bool> {
        match *self.types.node(c) {
            Node::Array(_, 0) => return Ok(true),
            Node::Array(inner, _) | Node::Uninit(inner) => return self.has_empty_array(inner),
            _ => {}
        }
        let layout = self.types.layout(c)?;
        if let Parts::Variants(variants) = &layout.parts
            && layout.size > 0
        {
            for (_, field) in variants.iter().flatten() {
                if self.has_empty_array(*field)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Whether a type is one of the library's slices. This is `is_slice` in
    /// `compiler/backend/abi/ffi/foreign/src/crossing.rt`.
    pub(crate) fn is_slice(&self, c: C) -> bool {
        let Node::Instance(id, _) = *self.types.node(c) else {
            return false;
        };
        let core = ItemId::root("core");
        let (slice, str) = (core.child("slice"), core.child("str"));
        [
            slice.child("RefSlice"),
            slice.child("MutSlice"),
            str.child("RefStr"),
        ]
        .contains(&id)
    }

    /// Every type that a value of this one has in it, and that the elements of its slices have.
    fn types_within(&self, c: C) -> HashSet<C> {
        let (mut left, mut found) = (vec![c], HashSet::new());
        while let Some(next) = left.pop() {
            if !found.insert(next) {
                continue;
            }
            match self.types.node(next) {
                Node::Uninit(inner) => left.push(*inner),
                Node::Instance(_, elements) if self.is_slice(next) => left.extend(elements.iter()),
                _ => {}
            }
            // Only the elements of a slice can have no layout, and those don't go to C themselves.
            match self.types.layout(next).map(|layout| &layout.parts) {
                Ok(Parts::Elements(element, ..)) => left.push(*element),
                Ok(Parts::Variants(variants)) => {
                    left.extend(variants.iter().flatten().map(|(_, field)| *field));
                }
                Ok(Parts::None) | Err(_) => {}
            }
        }
        found
    }

    /// Fails if a type that a declaration for C names has something in it that C has nothing like.
    pub(crate) fn check_value_for_c(&self, c: C) -> Known<()> {
        let is_vector = |part: &C| matches!(self.types.node(*part), Node::Simd(..));
        if self.types_within(c).iter().any(is_vector) {
            let name = self.types.name(c);
            return refused(format!(
                "passing the vector in `{name}` to or from C isn't supported"
            ));
        }
        Ok(())
    }
}
