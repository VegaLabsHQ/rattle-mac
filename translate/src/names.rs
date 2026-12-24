//! The symbols of what a program defines. No other file makes one of these.
//!
//! A symbol is a hash of what the item is, and the item's path. The hash is of the item's id and of its
//! generic arguments, and of nothing else, so an edit elsewhere in the program leaves it as it was.

use crate::c::global;
use crate::collect::Item;
use crate::emit::Unit;
use crate::mir::{ItemId, Ty};
use crate::types::{C, Layout, Node};
use std::fmt::Write;
use std::iter::once;

/// The function in place of a method that a table should have, but whose type arguments nest too deeply.
pub(crate) const TOO_DEEP: &str = "@rattle_method_too_deep";

/// The function that the runtime calls.
pub(crate) const MAIN: &str = "@rattle_main";

/// What the runtime has to know of a program that C calls. It is `struct rattle_program` in `runtime/runtime.h`.
pub(crate) const PROGRAM: &str = "@rattle_program";

/// The function that makes each thread local what it is in a new thread.
pub(crate) const CLEAR_LOCALS: &str = "@rattle_clear_locals";

/// The most characters of an item's own name that its symbol keeps.
const MAX_NAME: usize = 400;

/// What a hash is of. The hashes of two kinds differ even if all else is the same.
#[derive(Clone, Copy)]
enum Kind {
    Function,
    Table,
    Static,
    ThreadLocal,
    Layout,
    Scalar,
    Array,
    Simd,
    Uninit,
    Instance,
    Const,
    Witness,
    Number,
    Entry,
    Program,
}

/// Adds a word to a hash. For any hash, two words give two hashes. It is the last step of MurmurHash3.
fn mix(hash: u64, word: u64) -> u64 {
    let mut hash = hash ^ word;
    for factor in [0xff51_afd7_ed55_8ccd, 0xc4ce_b9fe_1a85_ec53] {
        hash = (hash ^ hash >> 33).wrapping_mul(factor);
    }
    hash ^ hash >> 33
}

fn hash(kind: Kind, words: impl IntoIterator<Item = u64>) -> u64 {
    words.into_iter().fold(mix(0, kind as u64 + 1), mix)
}

/// The hash of an item with generic arguments, whose own hashes are given.
fn hash_with(kind: Kind, id: ItemId, arguments: impl ExactSizeIterator<Item = u64>) -> u64 {
    let count = arguments.len() as u64;
    hash(kind, once(id.0).chain(once(count)).chain(arguments))
}

/// The hash of a type, a constant or a witness. It is made of the hashes of its parts, and not of their
/// handles, whose numbers depend on what else the program has.
pub(crate) fn hash_node(node: &Node, hash_of: impl Fn(C) -> u64) -> u64 {
    match node {
        Node::Scalar(ty) => {
            let [kind, which] = match *ty {
                Ty::Unit => [0, 0],
                Ty::Bool => [1, 0],
                Ty::Usize => [2, 0],
                Ty::Isize => [3, 0],
                Ty::RawPointer => [4, 0],
                Ty::NonNull => [5, 0],
                Ty::Int(int) => [6, int as u64],
                Ty::Float(format) => [7, format as u64],
                Ty::MaybeNan(format) => [8, format as u64],
                Ty::Term(index) => [9, u64::from(index)],
            };
            hash(Kind::Scalar, [kind, which])
        }
        Node::Array(element, count) => hash(Kind::Array, [hash_of(*element), *count]),
        Node::Simd(lane, count) => hash(Kind::Simd, [hash_of(*lane), *count]),
        Node::Uninit(inner) => hash(Kind::Uninit, [hash_of(*inner)]),
        Node::Instance(id, arguments) => {
            hash_with(Kind::Instance, *id, arguments.iter().map(|it| hash_of(*it)))
        }
        Node::Const(number) => hash(Kind::Const, [*number]),
        Node::Witness(id, arguments) => {
            hash_with(Kind::Witness, *id, arguments.iter().map(|it| hash_of(*it)))
        }
    }
}

/// The symbol of an item with this hash and path. The hash comes first, so that the paths of two items may
/// be alike in all that is left of them.
fn symbol(hash: u64, path: &str) -> String {
    let mut out = format!("@\"{hash:016x}.");
    // [`with_program`] finds symbols by their `@`.
    let is_kept = |c: char| (' '..='~').contains(&c) && !"\"\\@".contains(c);
    out.extend(
        path.chars()
            .take(MAX_NAME)
            .map(|c| if is_kept(c) { c } else { '_' }),
    );
    out.push('"');
    out
}

/// Puts a program's name in front of the symbols of all that it defines, in the text of a module. Many programs can then
/// be in one executable, though they have the same items. No other part of the text has an `@`.
pub(crate) fn with_program(text: &str, program: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._$".contains(c);
    let mut parts = text.split('@');
    let mut out = String::from(parts.next().unwrap_or_default());
    for part in parts {
        if let Some(own) = part.strip_prefix('"') {
            write!(out, "@\"{program}.{own}")
        } else {
            let (name, after) = part.split_at(part.find(|c| !is_plain(c)).unwrap_or(part.len()));
            // The others are of the runtime and of LLVM.
            let ours = [MAIN, TOO_DEEP, PROGRAM, CLEAR_LOCALS];
            if ours.iter().any(|own| own[1..] == *name) {
                write!(out, "@\"{program}.{name}\"{after}")
            } else {
                write!(out, "@{part}")
            }
        }
        .expect("a string takes any text");
    }
    out
}

impl Unit<'_> {
    /// The hash of a function with these generic arguments.
    pub(crate) fn function_hash(&self, id: ItemId, arguments: &[C]) -> u64 {
        let hashes = arguments.iter().map(|it| self.types.hash(*it));
        hash_with(Kind::Function, id, hashes)
    }

    /// The symbol of a function whose hash this is.
    pub(crate) fn function_symbol(&self, id: ItemId, hash: u64) -> String {
        symbol(hash, &self.types.program.name(id))
    }

    /// The hash of the function that C calls in place of one of the program's.
    pub(crate) fn entry_hash(&self, id: ItemId) -> u64 {
        hash(Kind::Entry, [id.0])
    }

    /// The symbol of that function, which exists from then on. If C knows it by a name, it is that.
    pub(crate) fn entry_symbol(&self, id: ItemId) -> String {
        let hash = self.entry_hash(id);
        self.claim(hash, Item::Entry(id));
        match self.types.program.border.export(id) {
            Some(name) => global(name),
            None => symbol(hash, &format!("{}::entry", self.types.program.name(id))),
        }
    }

    /// The symbol of what the runtime has to know of the program, which it has from then on.
    pub(crate) fn program_symbol(&self) -> &'static str {
        self.claim(hash(Kind::Program, []), Item::Program);
        PROGRAM
    }

    /// The hash of a witness's table.
    pub(crate) fn table_hash(&self, witness: C) -> u64 {
        hash(Kind::Table, [self.types.hash(witness)])
    }

    /// The symbol of a witness's table, which exists from then on.
    pub(crate) fn table_symbol(&self, witness: C) -> String {
        let hash = self.table_hash(witness);
        self.claim(hash, Item::Table(witness));
        let found = self.types.as_witness(witness);
        let (id, _) = found.expect("only a witness has a table");
        symbol(hash, &self.types.program.name(id))
    }

    /// The symbol of the size and alignment of the types that have this layout.
    pub(crate) fn layout_symbol(&self, layout: &Layout) -> String {
        let (size, align) = (layout.size, layout.align);
        let hash = hash(Kind::Layout, [size, align]);
        self.claim(hash, Item::Layout(size, align));
        symbol(hash, &format!("layout.{size}.{align}"))
    }

    /// The symbol of a number that a table has the address of.
    pub(crate) fn number_symbol(&self, number: u64) -> String {
        let hash = hash(Kind::Number, [number]);
        self.claim(hash, Item::Number(number));
        symbol(hash, &format!("number.{number}"))
    }

    /// The hash of a static that the program defines.
    pub(crate) fn static_hash(&self, id: ItemId) -> u64 {
        hash(Kind::Static, [id.0])
    }

    /// The symbol of a static that the program defines, which it has from then on.
    pub(crate) fn static_symbol(&self, id: ItemId) -> String {
        let hash = self.static_hash(id);
        self.claim(hash, Item::Static(id));
        symbol(hash, &self.types.program.name(id))
    }

    /// The hash of a thread local.
    pub(crate) fn thread_local_hash(&self, id: ItemId) -> u64 {
        hash(Kind::ThreadLocal, [id.0])
    }

    /// The symbol of a thread local, which the program has from then on.
    pub(crate) fn thread_local_symbol(&self, id: ItemId) -> String {
        let hash = self.thread_local_hash(id);
        self.claim(hash, Item::ThreadLocal(id));
        symbol(hash, &self.types.program.name(id))
    }
}
