//! What LLVM is told of values that it can't see the origin of: those that are loaded, passed and returned.
//!
//! A fact here is a promise, and a wrong one changes results silently. So each is something without which the official
//! semantics gives the program no meaning. These are its lines, below `logic/semantics` of the official source:
//!
//! | Fact | Why it holds |
//! |---|---|
//! | A loaded scalar is initialized: `noundef` | A load gives what the layout's `decode` makes of the bytes, and nothing is a fault (`denotation/src/Expressions.antt:264-266`). For each scalar, `decode` starts with `read_number` (`language/src/Layout/Scalars.antt:72, 88, 99, 139`), which gives nothing if a byte is uninitialized (`language/src/Bytes.antt:67-82`) |
//! | So is a part of an argument or a result that all values of its type have | A call and a return fault unless the value has the type (`denotation/src/Denotation.antt:257-265`), and "compiled code may trust its arguments" (`:280-281`). Only a `maybe_uninit`, padding and the room of another variant hold uninitialized bytes (`language/src/Layout/Scalars.antt:176-188`, `Layout/Shapes.antt:39-46`) |
//! | A `non_null` isn't null: `nonnull` | The lowest address of its layout is 1, for `encode` and `decode` alike (`language/src/Layout/Scalars.antt:124-151`). A value has a type only if `encode` takes it (`denotation/src/Context.antt:65-66`) |
//! | A `bool` is 0 or 1: `range` | `language/src/Layout/Scalars.antt:61-72` |
//! | The integer in a type with a valid range is in that: `range` | `restricted`, in `language/src/Layout/Scalars.antt:159-169` |
//! | A tag is one of the type's, if every variant has one: `range` | `variant_of_tag` gives nothing for another (`language/src/Layout/Shapes.antt:59-74`), and that is a fault (`denotation/src/Expressions.antt:269-275`) |
//! | In the variant without a tag, no tag is in the tag's place: `assume` | The tags are numbers of that variant's niche (`language/src/Layout/Rules.antt:242-272`), and those are what no valid value has there (`Layout/Scalars.antt:25-28`). An assignment faults unless the value has the type (`denotation/src/Denotation.antt:167-173`) |
//!
//! There is no aliasing model (`README.md:68`). So nothing here says that what two references point to is apart, or that it can
//! be read: `noalias` and `dereferenceable` have no such line. Neither have `nsw`, `nuw` and `inbounds`, since `offset` wraps
//! (`README.md:66`).

use crate::arith::T;
use crate::mir::Ty;

/// What each valid value of a type has in some of its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    /// They may be uninitialized.
    Nothing,
    /// They are initialized.
    Defined,
    /// They are an address, and not that of null.
    NonNull,
    /// They are a number from the first to the last of these.
    Numbers(u64, u64),
}

impl Fact {
    /// Of all values of a scalar, or of a vector of them.
    pub(crate) fn of(t: T) -> Fact {
        match (t.s, t.n) {
            (Ty::Bool, None) => Fact::Numbers(0, 1),
            (Ty::NonNull, None) => Fact::NonNull,
            _ => Fact::Defined,
        }
    }

    /// Of a number that is one of these.
    pub(crate) fn one_of(numbers: impl Iterator<Item = u64>) -> Fact {
        let each = numbers.map(|number| Fact::Numbers(number, number));
        each.reduce(Fact::or).unwrap_or(Fact::Nothing)
    }

    /// What is still known if this or the other holds.
    pub(crate) fn or(self, other: Fact) -> Fact {
        match (self, other) {
            _ if self == other => self,
            (Fact::Nothing, _) | (_, Fact::Nothing) => Fact::Nothing,
            (Fact::Numbers(a, b), Fact::Numbers(c, d)) => Fact::Numbers(a.min(c), b.max(d)),
            _ => Fact::Defined,
        }
    }

    /// LLVM's words for it, of a value that LLVM has as this type. They are whether the value is initialized, whether it is an
    /// address that isn't null, and its range, whose end is the number after the last.
    fn words(self, ty: &str) -> (bool, bool, Option<(u64, u64)>) {
        let bits: Option<u32> = ty.strip_prefix('i').and_then(|bits| bits.parse().ok());
        match (self, bits) {
            (Fact::Nothing, _) => (false, false, None),
            (Fact::NonNull, _) if ty == "ptr" => (true, true, None),
            (Fact::Numbers(first, last), Some(bits @ ..=64)) => {
                let largest = u64::MAX >> (64 - bits);
                let is_any = first == 0 && last >= largest;
                let range = (first, last.wrapping_add(1) & largest);
                (true, false, (!is_any).then_some(range))
            }
            _ => (true, false, None),
        }
    }

    /// The end of a load of this type.
    pub(crate) fn of_load(self, ty: &str) -> String {
        let (is_defined, is_address, range) = self.words(ty);
        let mut out = String::new();
        if is_address {
            out += ", !nonnull !{}";
        }
        if let Some((first, past)) = range {
            out += &format!(", !range !{{{ty} {first}, {ty} {past}}}");
        }
        if is_defined {
            out += ", !noundef !{}";
        }
        out
    }

    /// The attributes of a parameter or a result of this type.
    pub(crate) fn of_passed(self, ty: &str) -> String {
        let (is_defined, is_address, range) = self.words(ty);
        let mut out = Vec::new();
        if is_defined {
            out.push("noundef".to_string());
        }
        if is_address {
            out.push("nonnull".into());
        }
        if let Some((first, past)) = range {
            out.push(format!("range({ty} {first}, {past})"));
        }
        out.join(" ")
    }
}
