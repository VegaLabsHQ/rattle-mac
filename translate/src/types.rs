// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! Concrete types, constants and witnesses, and how types lie in memory.
//!
//! The rules are those of `logic/semantics/language/src/{Types,Layout}.antt` and `Layout/Rules.antt`,
//! in the same order and mostly with the same names.

use crate::c::record::Border;
use crate::debug::Files;
use crate::file::references::Borrowing;
use crate::file::{Bodies, Defined};
use crate::mir::{
    Declaration, Format, Generics, Impl, IntTy, ItemId, Repr, Static, Term, TermIndex, ThreadLocal,
    Ty, TypeDefinition,
};
use crate::names::hash_node;
use crate::shared::{Arena, Sharded};
use crate::{Sanitizer, Sources, Variadics};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

/// What several owners hold and none changes. The owners may be of several threads.
pub type Shared<T> = std::sync::Arc<T>;

/// Why something has no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lack {
    /// The official semantics gives it none either, as for a type that is too large or nests too deeply.
    /// The program is fine, and aborts with `type_overflow` if it gets to the code that needs the value.
    TypeOverflow,
    /// A witness is asked for something that its trait doesn't have, or has as something of another kind, such as a type
    /// in place of a witness. The official semantics leaves that undefined. In code that is made for each of several
    /// witnesses, this is only so for those that never get there: which one a table has is known when the program runs.
    /// Elsewhere the input is damaged.
    Misfit(String),
    /// A value of one type is given for one of another type, which the official semantics leaves undefined too. That is so
    /// where a scope opens the table of a `dyn` for a witness of the same trait with other arguments, which never gets
    /// there, and in the generic functions that only such a scope calls. Elsewhere the input is damaged, or what was
    /// translated before is wrong.
    OtherType(String),
    /// The input is damaged, or has something that isn't translated. This refuses the whole build.
    Refused(String),
}

/// A value, or why there is none.
pub type Known<T> = Result<T, Lack>;

/// Refuses the build, for this reason.
pub fn refused<T>(why: impl Into<String>) -> Known<T> {
    Err(Lack::Refused(why.into()))
}

/// Says what a witness is asked for that its trait doesn't have, or has as something else.
pub fn misfit<T>(why: String) -> Known<T> {
    Err(Lack::Misfit(why))
}

/// A type, a constant or a witness. Equal ones have equal handles.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct C(pub u32);

/// What a handle stands for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Node {
    /// `usize` and `isize` are `u64` and `i64` here.
    Scalar(Ty),
    Array(C, u64),
    Simd(C, u64),
    Uninit(C),
    Instance(ItemId, Shared<[C]>),
    Const(u64),
    Witness(ItemId, Shared<[C]>),
}

/// Numbers that some bytes of a valid value never hold.
#[derive(Clone, Copy, Debug, Default)]
pub struct Niche {
    pub offset: u64,
    pub size: u64,
    pub start: u128,
    pub count: u128,
}

/// Where a type's fields are, with their types.
#[derive(Debug)]
pub enum Parts {
    None,
    /// The type, size and number of the elements.
    Elements(C, u64, u64),
    /// The offset and type of each field of each variant.
    Variants(Vec<Vec<(u64, C)>>),
}

/// How a type's values lie in memory.
#[derive(Debug)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    pub inhabited: bool,
    pub niche: Niche,
    pub parts: Parts,
    /// Where the tag is, and its size.
    pub tag: (u64, u64),
    pub tags: Vec<Option<u64>>,
    pub untagged: Option<u32>,
    /// The first and the last number that its only field can be, if the type says so.
    pub valid: Option<(u64, u64)>,
}

impl Layout {
    fn plain(size: u64, align: u64, niche: Niche) -> Self {
        Layout {
            size,
            align,
            inhabited: true,
            niche,
            parts: Parts::None,
            tag: (0, 0),
            tags: Vec::new(),
            untagged: None,
            valid: None,
        }
    }

    /// How many fields a variant has.
    pub fn field_count(&self, variant: u32) -> Option<u64> {
        match &self.parts {
            Parts::Elements(_, _, count) => (variant == 0).then_some(*count),
            Parts::Variants(all) => all.get(variant as usize).map(|fields| fields.len() as u64),
            Parts::None => None,
        }
    }

    /// The offset and type of a field.
    pub fn field(&self, variant: u32, index: u64) -> Known<(u64, C)> {
        let found = match &self.parts {
            Parts::Elements(ty, size, count) => {
                (variant == 0 && index < *count).then(|| (index * size, *ty))
            }
            Parts::Variants(all) => all
                .get(variant as usize)
                .and_then(|fields| fields.get(usize::try_from(index).ok()?))
                .copied(),
            Parts::None => None,
        };
        found.ok_or_else(|| {
            Lack::Refused(format!(
                "no field {index} is in variant {variant} of a type"
            ))
        })
    }
}

/// What the program's files define.
pub struct Program<'a> {
    /// How deeply types can nest by value, and how long a chain of associated types can be.
    pub max_type_depth: u32,
    /// Only those with a body.
    pub functions: HashMap<ItemId, &'a Defined>,
    /// Which of their parameters are references whose promises hold.
    pub borrowing: HashMap<ItemId, &'a Borrowing>,
    pub types: HashMap<ItemId, &'a TypeDefinition>,
    pub impls: HashMap<ItemId, &'a Impl>,
    /// How many parts each impl of a trait has.
    pub part_counts: HashMap<ItemId, u64>,
    pub locals: HashMap<ItemId, &'a ThreadLocal>,
    pub statics: HashMap<ItemId, &'a Static>,
    pub names: HashMap<ItemId, &'a str>,
    /// The name of each crate.
    pub crates: Vec<&'a str>,
    /// The crate that each item is of, by its position in that list.
    pub homes: HashMap<ItemId, usize>,
    /// The records of the functions at the border with C.
    pub border: Border,
    /// The functions of C that take any number of arguments.
    pub variadics: &'a Variadics,
    /// The paths of the source files, if the modules are to say where their functions are from.
    pub(crate) files: Option<Files<'a>>,
    /// What the program is to check while it runs, if anything.
    pub sanitizer: Option<Sanitizer>,
    /// Whether a function that ends with a call keeps its frame until that has returned.
    pub keeps_frames: bool,
}

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

fn hash_byte(hash: u64, byte: u8) -> u64 {
    (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3)
}

impl ItemId {
    /// The id of an item in this one.
    pub fn child(self, name: &str) -> ItemId {
        ItemId(hash_byte(name.bytes().fold(self.0, hash_byte), 0xff))
    }

    /// The id of a crate.
    pub fn root(name: &str) -> ItemId {
        ItemId(FNV_OFFSET_BASIS).child(name)
    }
}

impl<'a> Program<'a> {
    /// Puts a program's crates together. Two items can't share an id.
    pub fn new(crates: &'a [Bodies], sources: Sources<'a>) -> Result<Self, Vec<String>> {
        let mut program = Program {
            max_type_depth: crates.first().map_or(0, |b| b.max_type_depth),
            functions: HashMap::new(),
            borrowing: HashMap::new(),
            types: HashMap::new(),
            impls: HashMap::new(),
            part_counts: HashMap::new(),
            locals: HashMap::new(),
            statics: HashMap::new(),
            names: HashMap::new(),
            crates: Vec::new(),
            homes: HashMap::new(),
            border: Border::default(),
            variadics: sources.variadics,
            sanitizer: sources.sanitizer,
            keeps_frames: sources.keeps_frames,
            files: None,
        };
        for bodies in crates {
            let Some((name, _)) = bodies.versions.own.first() else {
                return Err(vec!["a crate has no name".into()]);
            };
            program.crates.push(name);
            let borrowing = bodies.borrowing.iter().map(|it| (it.id, it));
            program.borrowing.extend(borrowing);
            for function in &bodies.functions {
                program.claim(function.id, &function.name)?;
                if function.function.is_some() {
                    program.functions.insert(function.id, function);
                }
            }
            for declared in &bodies.declarations {
                let id = declared.id;
                program.claim(id, &declared.name)?;
                match &declared.declaration {
                    Declaration::Type(it) => drop(program.types.insert(id, it)),
                    Declaration::Impl(it) => {
                        program.count_parts(it, &declared.name)?;
                        program.impls.insert(id, it);
                    }
                    Declaration::ThreadLocal(it) => drop(program.locals.insert(id, it)),
                    Declaration::Static(it) => drop(program.statics.insert(id, it)),
                }
            }
        }
        // The headers of what one crate declares and another defines.
        for function in crates.iter().flat_map(|bodies| &bodies.linked) {
            program.names.entry(function.id).or_insert(&function.name);
        }
        let statics = program.statics.iter().map(|(id, found)| (*id, *found));
        let path_of = |id| program.functions.get(&id).map(|found| found.name.as_str());
        program.border = Border::new(statics, path_of)?;
        if sources.has_debug_info {
            let statics = program.statics.iter();
            let named = statics.filter_map(|(id, found)| Some((*program.names.get(id)?, *found)));
            program.files = Some(Files::new(named)?);
        }
        Ok(program)
    }

    /// Adds an item of the last crate so far.
    fn claim(&mut self, id: ItemId, name: &'a str) -> Result<(), Vec<String>> {
        self.homes.insert(id, self.crates.len() - 1);
        match self.names.insert(id, name) {
            None => Ok(()),
            Some(other) => Err(vec![format!(
                "`{other}` and `{name}` have the same id {id:?}"
            )]),
        }
    }

    /// The impls of a trait have its parts, so all have as many. Where a table has what follows them depends on
    /// that, and code that reads a table doesn't know which impl it is of.
    fn count_parts(&mut self, it: &Impl, name: &str) -> Result<(), Vec<String>> {
        let own = it.parts.len() as u64;
        let count = *self.part_counts.entry(it.trait_id).or_insert(own);
        if count == own {
            return Ok(());
        }
        let trait_name = self.name(it.trait_id);
        Err(vec![format!(
            "`{name}` has {own} parts, but another impl of `{trait_name}` has {count}"
        )])
    }

    /// An item's path, or its id if no file names it.
    pub fn name(&self, id: ItemId) -> String {
        self.names
            .get(&id)
            .map_or_else(|| format!("{id:?}"), |name| (*name).to_string())
    }
}

/// What is known of a value that may lie too deep to be found. More levels only ever find more.
struct Memo<T> {
    /// The value, and how many levels were enough to find it.
    found: Option<(u32, Known<T>)>,
    /// This many levels find nothing.
    too_few: u32,
}

impl<T> Default for Memo<T> {
    fn default() -> Self {
        Memo {
            found: None,
            too_few: 0,
        }
    }
}

impl<T: Clone> Memo<T> {
    /// What this many levels find, if that is known.
    fn get(&self, levels: u32) -> Option<Known<T>> {
        if levels <= self.too_few {
            return Some(Err(Lack::TypeOverflow));
        }
        let (enough, value) = self.found.as_ref()?;
        (levels >= *enough).then(|| value.clone())
    }

    fn note(&mut self, levels: u32, value: Known<T>) {
        if matches!(value, Err(Lack::TypeOverflow)) {
            self.too_few = self.too_few.max(levels);
        } else {
            self.found = Some((levels, value));
        }
    }
}

/// The types, constants and witnesses that all threads have made. A handle means the same to each of them.
#[derive(Default)]
pub struct Interner {
    all: Arena<Interned>,
    handles: Sharded<Node, C>,
}

struct Interned {
    node: Node,
    /// How deeply its arguments nest.
    depth: u32,
    hash: u64,
    /// How it lies in memory, once a thread has found that out.
    layout: OnceLock<Known<Shared<Layout>>>,
}

impl Interner {
    fn get(&self, c: C) -> &Interned {
        self.all.get(c.0)
    }

    /// The handle of what no thread may have made yet.
    fn make(&self, node: &Node) -> C {
        let hash = hash_node(node, |c| self.get(c).hash);
        let mut handles = self.handles.part(hash);
        if let Some(c) = handles.get(node) {
            return *c;
        }
        let depth_of = |c: &C| self.get(*c).depth;
        let depth = match node {
            Node::Scalar(_) | Node::Const(_) => 0,
            Node::Array(c, _) | Node::Simd(c, _) | Node::Uninit(c) => 1 + depth_of(c),
            Node::Instance(_, args) | Node::Witness(_, args) => {
                1 + args.iter().map(depth_of).max().unwrap_or(0)
            }
        };
        let c = C(self.all.add(Interned {
            node: node.clone(),
            depth,
            hash,
            layout: OnceLock::new(),
        }));
        handles.insert(node.clone(), c);
        c
    }
}

/// The types, constants and witnesses of a program, and what one thread knows of them.
pub struct Types<'a> {
    pub program: &'a Program<'a>,
    interner: &'a Interner,
    /// The handles that this thread has asked for.
    handles: RefCell<HashMap<Node, C>>,
    layouts: RefCell<HashMap<C, Memo<Shared<Layout>>>>,
    /// What `may_change_unseen` gives.
    pub(crate) changing: RefCell<HashMap<C, bool>>,
    parts: RefCell<HashMap<(C, u32), Memo<C>>>,
}

/// The values of an item's parameters and terms. A term is evaluated when it is first used, since one
/// with no value is harmless until then.
#[derive(Clone)]
pub struct Env<'a> {
    terms: Vec<Option<&'a Term>>,
    values: RefCell<Vec<Option<Known<C>>>>,
    /// How long a chain of associated types these terms may start.
    levels: u32,
}

impl<'a> Env<'a> {
    fn new(generics: &'a Generics, arguments: &[C], levels: u32) -> Known<Self> {
        if arguments.len() != generics.parameter_count as usize {
            return refused(format!(
                "{} generic arguments are given where {} are declared",
                arguments.len(),
                generics.parameter_count
            ));
        }
        let mut env = Env {
            terms: Vec::new(),
            values: RefCell::default(),
            levels,
        };
        for argument in arguments {
            env.push(*argument);
        }
        env.extend(&generics.terms);
        Ok(env)
    }

    /// Adds a value.
    pub fn push(&mut self, value: C) {
        self.terms.push(None);
        self.values.get_mut().push(Some(Ok(value)));
    }

    /// Adds terms, which may use what is here already.
    pub fn extend(&mut self, terms: &'a [Term]) {
        for term in terms {
            self.terms.push(Some(term));
            self.values.get_mut().push(None);
        }
    }

    /// How many parameters and terms there are.
    pub fn len(&self) -> u32 {
        self.terms.len() as u32
    }
}

/// How deeply generic arguments may nest.
///
/// This isn't the official limit on types, which counts only what nests by value. A generic function is
/// copied for each list of arguments, so one that calls itself with ever larger types would need copies
/// without end. The copies stop here, and the call that would need the next one aborts with
/// `type_overflow`. Any smaller type is unaffected, even one that nests deeper than the official limit
/// behind pointers.
///
/// A file that lets types nest even deeper by value has that as its limit here too, since such a type may
/// be an argument.
pub const MAX_ARGUMENT_DEPTH: u32 = 300;

/// The size of the largest type, which is the largest `isize`.
pub const MAX_TYPE_SIZE: u64 = i64::MAX as u64;

/// The largest alignment of a type.
const MAX_ALIGN: u64 = 1 << 62;

impl<'a> Types<'a> {
    /// What a thread knows at first of the types of a program, which is nothing.
    pub fn new(program: &'a Program<'a>, interner: &'a Interner) -> Self {
        Types {
            program,
            interner,
            handles: RefCell::default(),
            layouts: RefCell::default(),
            changing: RefCell::default(),
            parts: RefCell::default(),
        }
    }

    /// The handle of a type, a constant or a witness.
    pub fn make(&self, node: Node) -> C {
        if let Some(c) = self.handles.borrow().get(&node) {
            return *c;
        }
        let c = self.interner.make(&node);
        self.handles.borrow_mut().insert(node, c);
        c
    }

    fn argument_depth(&self, c: C) -> u32 {
        self.interner.get(c).depth
    }

    /// What a handle stands for.
    pub fn node(&self, c: C) -> &'a Node {
        &self.interner.get(c).node
    }

    /// The hash of what a handle stands for, which doesn't depend on what else the program has.
    pub fn hash(&self, c: C) -> u64 {
        self.interner.get(c).hash
    }

    /// The handle of a scalar type.
    pub fn scalar(&self, ty: Ty) -> C {
        self.make(Node::Scalar(match ty {
            Ty::Usize => Ty::Int(IntTy::U64),
            Ty::Isize => Ty::Int(IntTy::I64),
            _ => ty,
        }))
    }

    /// The values of an item's parameters and terms, for these arguments.
    pub fn env(&self, generics: &'a Generics, arguments: &[C]) -> Known<Env<'a>> {
        Env::new(generics, arguments, self.program.max_type_depth)
    }

    /// The values of the terms of an item with no parameters.
    pub fn env_of(&self, terms: &'a [Term]) -> Env<'a> {
        let levels = self.program.max_type_depth;
        let mut env = Env {
            terms: Vec::new(),
            values: RefCell::default(),
            levels,
        };
        env.extend(terms);
        env
    }

    /// A type with its term filled in.
    pub fn resolve(&self, env: &Env<'a>, ty: Ty) -> Known<C> {
        match ty {
            Ty::Term(index) => self.lookup(env, index),
            _ => Ok(self.scalar(ty)),
        }
    }

    /// The value of a parameter or a term.
    pub fn lookup(&self, env: &Env<'a>, index: TermIndex) -> Known<C> {
        let at = index as usize;
        let slot = env.values.borrow().get(at).cloned();
        let term = match slot {
            None => return refused(format!("there is no term {index}")),
            Some(Some(known)) => return known,
            Some(None) => env.terms[at].expect("only a parameter has no term, and it has a value"),
        };
        let most = MAX_ARGUMENT_DEPTH.max(self.program.max_type_depth);
        let value = self.term(env, index, term).and_then(|c| {
            if self.argument_depth(c) <= most {
                Ok(c)
            } else {
                Err(Lack::TypeOverflow)
            }
        });
        env.values.borrow_mut()[at] = Some(value.clone());
        value
    }

    fn lookup_all(&self, env: &Env<'a>, indices: &[TermIndex]) -> Known<Vec<C>> {
        indices
            .iter()
            .map(|index| self.lookup(env, *index))
            .collect()
    }

    /// What a term uses, which has to come before it.
    fn earlier(&self, env: &Env<'a>, own: TermIndex, index: TermIndex) -> Known<C> {
        if index < own {
            return self.lookup(env, index);
        }
        refused(format!(
            "the term {own} uses the term {index}, which doesn't come before it"
        ))
    }

    /// Fails unless a value of one type can be held as another. Only the two kinds of pointers can.
    pub fn check_alike(&self, wanted: C, given: C) -> Known<()> {
        if wanted == given || self.is_pointer(wanted) && self.is_pointer(given) {
            return Ok(());
        }
        let (wanted, given) = (self.name(wanted), self.name(given));
        Err(Lack::OtherType(format!(
            "a value of the type `{given}` is given for a `{wanted}`"
        )))
    }

    /// Whether a type is one of the two kinds of pointers.
    pub fn is_pointer(&self, c: C) -> bool {
        matches!(*self.node(c), Node::Scalar(Ty::RawPointer | Ty::NonNull))
    }

    /// Fails if no value of a type has these bits as a constant.
    pub fn check_constant(&self, c: C, bits: u128) -> Known<()> {
        let fits = |width: u32| bits.checked_shr(width).unwrap_or(0) == 0;
        let has_value = match *self.node(c) {
            Node::Scalar(Ty::Unit) | Node::Uninit(_) => bits == 0,
            Node::Scalar(Ty::Bool) => bits < 2,
            Node::Scalar(Ty::Int(int)) => fits(int.width()),
            Node::Scalar(Ty::Float(format) | Ty::MaybeNan(format)) => fits(format.width()),
            Node::Scalar(Ty::RawPointer) => fits(64),
            // The official semantics gives these no value, but the official backend takes them.
            Node::Scalar(Ty::NonNull) => bits != 0 && fits(64),
            _ => false,
        };
        if has_value {
            return Ok(());
        }
        refused(format!(
            "no constant of the type `{}` is {bits}",
            self.name(c)
        ))
    }

    /// The number that a constant is.
    pub fn as_const(&self, c: C) -> Known<u64> {
        match *self.node(c) {
            Node::Const(n) => Ok(n),
            _ => misfit(format!("`{}` was given for a number", self.name(c))),
        }
    }

    /// The value of the term at this position.
    fn term(&self, env: &Env<'a>, own: TermIndex, term: &Term) -> Known<C> {
        let lookup = |index: TermIndex| self.earlier(env, own, index);
        let lookup_all = |indices: &[TermIndex]| -> Known<Vec<C>> {
            indices.iter().map(|index| lookup(*index)).collect()
        };
        let resolve = |ty: Ty| match ty {
            Ty::Term(index) => lookup(index),
            _ => Ok(self.scalar(ty)),
        };
        let count = |index: TermIndex| self.as_const(lookup(index)?);
        Ok(self.make(match term {
            Term::Type(ty) => return resolve(*ty),
            Term::FixedArray(ty, n) => Node::Array(resolve(*ty)?, *n),
            Term::FixedSimd(ty, n) => Node::Simd(resolve(*ty)?, u64::from(*n)),
            Term::MaybeUninit(ty) => Node::Uninit(resolve(*ty)?),
            Term::Named(id, args) => Node::Instance(*id, lookup_all(args)?.into()),
            Term::Const(n) => Node::Const(*n),
            Term::Array(ty, n) => Node::Array(lookup(*ty)?, count(*n)?),
            Term::Simd(ty, n) => Node::Simd(lookup(*ty)?, count(*n)?),
            Term::Impl(id, args) => Node::Witness(*id, lookup_all(args)?.into()),
            Term::Part(witness, index) => {
                return self.part_within(lookup(*witness)?, *index, env.levels);
            }
            Term::Apply(witness, args) => {
                let witness = lookup(*witness)?;
                let (id, own) = self.as_witness(witness)?;
                let mut all = own.to_vec();
                all.extend(lookup_all(args)?);
                Node::Witness(id, all.into())
            }
        }))
    }

    /// A witness's impl and generic arguments, which may be only the first of those that the impl takes.
    pub fn as_witness(&self, c: C) -> Known<(ItemId, &'a [C])> {
        match self.node(c) {
            Node::Witness(id, args) => Ok((*id, args)),
            _ => misfit(format!("`{}` was given for a witness", self.name(c))),
        }
    }

    /// The impl that a witness is of.
    pub fn impl_of(&self, witness: C) -> Known<&'a Impl> {
        let (id, _) = self.as_witness(witness)?;
        match self.program.impls.get(&id) {
            Some(found) => Ok(found),
            None => refused(format!("no impl is declared as {}", self.program.name(id))),
        }
    }

    /// Whether a witness has all the arguments that its impl takes. One without has no parts or methods.
    pub fn is_whole(&self, witness: C) -> Known<bool> {
        let (found, (_, args)) = (self.impl_of(witness)?, self.as_witness(witness)?);
        Ok(args.len() == found.generics.parameter_count as usize)
    }

    /// A witness's associated type, or the witness of one of its supertraits.
    pub fn part(&self, witness: C, index: u32) -> Known<C> {
        self.part_within(witness, index, self.program.max_type_depth)
    }

    /// The same, if a chain of at most this many impls gives it. A chain is longer than one if a part is
    /// defined by the part of another witness.
    fn part_within(&self, witness: C, index: u32, levels: u32) -> Known<C> {
        let key = (witness, index);
        if let Some(known) = self.parts.borrow_mut().entry(key).or_default().get(levels) {
            return known;
        }
        let value = self.find_part(witness, index, levels - 1);
        self.parts
            .borrow_mut()
            .entry(key)
            .or_default()
            .note(levels, value.clone());
        value
    }

    fn find_part(&self, witness: C, index: u32, levels: u32) -> Known<C> {
        let (found, (_, args)) = (self.impl_of(witness)?, self.as_witness(witness)?);
        let env = Env::new(&found.generics, args, levels)?;
        match found.parts.get(index as usize) {
            Some(term) => self.lookup(&env, *term),
            None => misfit(format!("`{}` has no part {index}", self.name(witness))),
        }
    }

    /// A witness's method, as a function and all its generic arguments.
    pub fn method(
        &self,
        witness: C,
        trait_id: ItemId,
        index: u32,
        more: &[C],
    ) -> Known<(ItemId, Vec<C>)> {
        let (found, (_, args)) = (self.impl_of(witness)?, self.as_witness(witness)?);
        let method = found
            .methods
            .get(index as usize)
            .filter(|_| found.trait_id == trait_id);
        let Some(method) = method else {
            let (trait_name, witness) = (self.program.name(trait_id), self.name(witness));
            return misfit(format!(
                "`{witness}` has no method {index} of `{trait_name}`"
            ));
        };
        let env = self.env(&found.generics, args)?;
        let mut args = self.lookup_all(&env, &method.arguments)?;
        args.extend(more);
        Ok((method.function, args))
    }

    // ---- Layouts

    /// How a type lies in memory.
    pub fn layout(&self, c: C) -> Known<&'a Layout> {
        let known = &self.interner.get(c).layout;
        let found = known.get().unwrap_or_else(|| {
            // Two threads may both find it, and find the same.
            let layout = self.layout_within(c, self.program.max_type_depth.saturating_add(1));
            known.get_or_init(|| layout)
        });
        match found {
            Ok(layout) => Ok(layout),
            Err(lack) => Err(lack.clone()),
        }
    }

    /// The same, if the type nests at most this deeply by value. A scalar takes one level.
    fn layout_within(&self, c: C, levels: u32) -> Known<Shared<Layout>> {
        if let Some(known) = self.layouts.borrow_mut().entry(c).or_default().get(levels) {
            return known;
        }
        let layout = self.lay_out(c, levels - 1).and_then(|layout| {
            if layout.size <= MAX_TYPE_SIZE {
                Ok(Shared::new(layout))
            } else {
                Err(Lack::TypeOverflow)
            }
        });
        self.layouts
            .borrow_mut()
            .entry(c)
            .or_default()
            .note(levels, layout.clone());
        layout
    }

    /// Lays out a type whose fields may each nest this deeply.
    fn lay_out(&self, c: C, levels: u32) -> Known<Layout> {
        let elements = |element: C, count: u64| -> Known<Layout> {
            let e = self.layout_within(element, levels)?;
            Ok(Layout {
                size: e.size.checked_mul(count).ok_or(Lack::TypeOverflow)?,
                align: e.align,
                inhabited: count == 0 || e.inhabited,
                niche: if count == 0 {
                    Niche::default()
                } else {
                    e.niche
                },
                parts: Parts::Elements(element, e.size, count),
                tag: (0, 0),
                tags: Vec::new(),
                untagged: Some(0),
                valid: None,
            })
        };
        match self.node(c) {
            Node::Scalar(ty) => scalar_layout(*ty),
            Node::Array(element, count) => elements(*element, *count),
            Node::Simd(lane, count) => {
                let is_lane = matches!(*self.node(*lane), Node::Scalar(ty) if ty != Ty::Unit);
                if !is_lane || !count.is_power_of_two() {
                    return Err(Lack::TypeOverflow);
                }
                let layout = elements(*lane, *count)?;
                Ok(Layout {
                    align: layout.size,
                    ..layout
                })
            }
            Node::Uninit(inner) => {
                let inner = self.layout_within(*inner, levels)?;
                Ok(Layout::plain(inner.size, inner.align, Niche::default()))
            }
            Node::Instance(id, args) => {
                let Some(definition) = self.program.types.get(id).copied() else {
                    return refused(format!("no type is declared as {}", self.program.name(*id)));
                };
                let env = self.env(&definition.generics, args)?;
                let resolve = |fields: &Vec<Ty>| -> Known<Vec<C>> {
                    fields.iter().map(|ty| self.resolve(&env, *ty)).collect()
                };
                let variants: Vec<Vec<C>> = definition
                    .variants
                    .iter()
                    .map(resolve)
                    .collect::<Known<_>>()?;
                let bad = |what: &str| format!("the `repr` of `{}` has {what}", self.name(c));
                if let Some(what) = self.bad_repr(&definition.repr, &variants) {
                    return refused(bad(what));
                }
                let extents_of = |types: &Vec<C>| -> Known<Vec<Shared<Layout>>> {
                    types
                        .iter()
                        .map(|ty| self.layout_within(*ty, levels))
                        .collect()
                };
                let extents = variants.iter().map(extents_of).collect::<Known<_>>()?;
                let layout = self.arrange(definition, &variants, extents);
                let layout = layout.ok_or(Lack::TypeOverflow)?;
                if !tags_differ(&layout.tags) {
                    return refused(bad("the same discriminant twice"));
                }
                Ok(layout)
            }
            Node::Const(_) | Node::Witness(..) => {
                misfit(format!("`{}` was given for a type", self.name(c)))
            }
        }
    }

    /// What makes no sense in a `repr`. The official compiler refuses a program with such a type.
    fn bad_repr(&self, repr: &Repr, variants: &[Vec<C>]) -> Option<&'static str> {
        let mut orders = variants.iter().zip(&repr.orders);
        if !orders.all(|(fields, order)| is_order(fields, order)) {
            return Some("an order that isn't one of its fields");
        }
        if !repr.align.is_power_of_two() || repr.align > MAX_ALIGN {
            return Some("an alignment that nothing can have");
        }
        if repr.tag.is_some_and(|int| tag_width(repr, int).is_none()) {
            return Some("a discriminant that its tag has no room for");
        }
        if !repr
            .valid
            .is_none_or(|range| self.can_restrict(repr, variants, range))
        {
            return Some("a range that its field can't have");
        }
        None
    }

    /// Lays out variants whose fields have these types and layouts, if that isn't too large.
    fn arrange(
        &self,
        definition: &TypeDefinition,
        variants: &[Vec<C>],
        extents: Vec<Vec<Shared<Layout>>>,
    ) -> Option<Layout> {
        let repr = &definition.repr;
        let mut cases = Vec::new();
        for (index, extents) in extents.into_iter().enumerate() {
            let order: &[u32] = repr.orders.get(index).map_or(&[], |order| order);
            let offsets = place(order, 0, &extents)?;
            let align = extents.iter().map(|e| e.align).fold(repr.align, u64::max);
            let size = round_up(fields_end(&offsets, &extents)?, align)?;
            let moved = |(offset, e): (&u64, &Shared<Layout>)| Niche {
                offset: offset + e.niche.offset,
                ..e.niche
            };
            let niche = best_niche(size, offsets.iter().zip(&extents).map(moved));
            cases.push(Case {
                index: index as u64,
                discriminant: repr
                    .discriminants
                    .get(index)
                    .copied()
                    .unwrap_or(index as i64),
                order,
                extents,
                size,
                align,
                niche,
            });
        }
        let plan = match repr.tag {
            Some(int) => in_front(&cases, tag_width(repr, int)?)?,
            None => best_plan(&cases)?,
        };
        let mut parts = Vec::new();
        for (case, types) in cases.iter().zip(variants) {
            let offsets = place(case.order, plan.starts[case.index as usize], &case.extents)?;
            parts.push(offsets.into_iter().zip(types.iter().copied()).collect());
        }
        // The end of a range may be past the largest number of the field, which then ends it.
        let valid = repr
            .valid
            .map(|(first, last)| (first, last.min(u64::MAX >> (64 - plan.size * 8))));
        let mut niche = plan.niche;
        if let Some((first, last)) = valid {
            let (count, past) = (1u128 << (plan.size * 8), last as u128 + 1);
            let (start, count) = (past % count, count - (past - first as u128));
            niche = Niche {
                offset: 0,
                size: plan.size,
                start,
                count,
            };
        }
        if definition.hides_niche {
            niche = Niche::default();
        }
        Some(Layout {
            size: plan.size,
            align: plan.align,
            inhabited: !cases.iter().all(Case::has_no_values),
            niche,
            parts: Parts::Variants(parts),
            tag: plan.tag,
            tags: plan.tags,
            untagged: plan.untagged,
            valid,
        })
    }

    /// Whether these variants can leave out the numbers outside a range, as only a struct of one integer can.
    /// That struct also has to have the size of its integer.
    fn can_restrict(&self, repr: &Repr, variants: &[Vec<C>], (first, last): (u64, u64)) -> bool {
        let [fields] = variants else { return false };
        let [field] = fields[..] else { return false };
        let Node::Scalar(Ty::Int(int)) = *self.node(field) else {
            return false;
        };
        let width = u64::from(int.width());
        let has_same_size = repr.tag.is_none() && repr.align * 8 <= width;
        has_same_size && width <= 64 && first <= last && u128::from(first) < 1u128 << width
    }

    /// For messages.
    pub fn name(&self, c: C) -> String {
        match self.node(c) {
            Node::Scalar(Ty::Int(i)) => format!("{i:?}").to_lowercase(),
            Node::Scalar(ty) => format!("{ty:?}"),
            Node::Array(e, n) => format!("[{}; {n}]", self.name(*e)),
            Node::Simd(e, n) => format!("Simd<{}, {n}>", self.name(*e)),
            Node::Uninit(e) => format!("MaybeUninit<{}>", self.name(*e)),
            Node::Const(n) => n.to_string(),
            Node::Instance(id, args) | Node::Witness(id, args) => {
                let name = self.program.name(*id);
                if args.is_empty() {
                    return name;
                }
                let args: Vec<String> = args.iter().map(|a| self.name(*a)).collect();
                format!("{name}<{}>", args.join(", "))
            }
        }
    }
}

fn scalar_layout(ty: Ty) -> Known<Layout> {
    let number = |size: u64, start: u128, count: u128| {
        Layout::plain(
            size,
            size,
            Niche {
                offset: 0,
                size,
                start,
                count,
            },
        )
    };
    let plain = |width: u32| {
        let size = u64::from(width) / 8;
        Layout::plain(size, size, Niche::default())
    };
    Ok(match ty {
        Ty::Unit => Layout::plain(0, 1, Niche::default()),
        Ty::Bool => number(1, 2, 254),
        Ty::RawPointer => number(8, 0, 0),
        Ty::NonNull => number(8, 0, 1),
        Ty::Int(int) => plain(int.width()),
        Ty::Float(format) | Ty::MaybeNan(format) => plain(format.width()),
        Ty::Usize | Ty::Isize | Ty::Term(_) => {
            return refused(format!(
                "{ty:?} was left in a type that should have been filled in"
            ));
        }
    })
}

/// Whether an order lists each field once, or is left out.
fn is_order(fields: &[C], order: &[u32]) -> bool {
    let is_listed = |number: u32| order.contains(&number);
    order.is_empty() || order.len() == fields.len() && (0..fields.len() as u32).all(is_listed)
}

/// The size of a tag of this type, if every discriminant fits it.
fn tag_width(repr: &Repr, int: IntTy) -> Option<u64> {
    let size = u64::from(int.width()) / 8;
    (size <= 8 && fits_in(size, repr.discriminants.iter().copied())).then_some(size)
}

fn fits_in(size: u64, numbers: impl Iterator<Item = i64> + Clone) -> bool {
    let below = numbers
        .clone()
        .map(|n| -i128::from(n))
        .max()
        .unwrap_or(0)
        .max(0);
    let above = numbers.map(i128::from).max().unwrap_or(0).max(0);
    let limit = 1i128 << (size * 8 - u64::from(below != 0));
    below <= limit && above < limit
}

fn tags_differ(tags: &[Option<u64>]) -> bool {
    let mut used: Vec<u64> = tags.iter().copied().flatten().collect();
    used.sort_unstable();
    used.windows(2).all(|pair| pair[0] != pair[1])
}

impl IntTy {
    pub fn width(self) -> u32 {
        match self {
            IntTy::U8 | IntTy::I8 => 8,
            IntTy::U16 | IntTy::I16 => 16,
            IntTy::U32 | IntTy::I32 => 32,
            IntTy::U64 | IntTy::I64 => 64,
            IntTy::U128 | IntTy::I128 => 128,
        }
    }
    pub fn is_signed(self) -> bool {
        matches!(
            self,
            IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64 | IntTy::I128
        )
    }
}
impl Format {
    pub fn width(self) -> u32 {
        match self {
            Format::Binary32 => 32,
            Format::Binary64 => 64,
        }
    }
}

struct Case<'o> {
    index: u64,
    discriminant: i64,
    order: &'o [u32],
    extents: Vec<Shared<Layout>>,
    size: u64,
    align: u64,
    niche: Niche,
}

impl Case<'_> {
    fn has_no_values(&self) -> bool {
        self.extents.iter().any(|e| !e.inhabited)
    }
    fn is_present(&self) -> bool {
        !(self.has_no_values() && self.extents.iter().all(|e| takes_no_room(e)))
    }
}

struct Plan {
    size: u64,
    align: u64,
    starts: Vec<u64>,
    tag: (u64, u64),
    tags: Vec<Option<u64>>,
    untagged: Option<u32>,
    niche: Niche,
}

fn takes_no_room(e: &Layout) -> bool {
    e.size == 0 && e.align == 1
}

// ---- Where fields go. A size that is too large for a `u64` is `None`.

fn round_up(n: u64, align: u64) -> Option<u64> {
    n.div_ceil(align).checked_mul(align)
}

fn place(order: &[u32], start: u64, extents: &[Shared<Layout>]) -> Option<Vec<u64>> {
    let mut offsets = vec![0; extents.len()];
    let mut end = start;
    for position in 0..extents.len() {
        let number = order.get(position).map_or(position, |n| *n as usize);
        offsets[number] = round_up(end, extents[number].align)?;
        end = offsets[number].checked_add(extents[number].size)?;
    }
    Some(offsets)
}

fn fields_end(offsets: &[u64], extents: &[Shared<Layout>]) -> Option<u64> {
    let ends = offsets
        .iter()
        .zip(extents)
        .map(|(offset, e)| offset.checked_add(e.size));
    ends.collect::<Option<Vec<u64>>>()
        .map(|ends| ends.into_iter().max().unwrap_or(0))
}

/// The largest niche. Of equals it is the first in memory, unless the last has more room before it than
/// the first has after it.
fn best_niche(size: u64, niches: impl Iterator<Item = Niche>) -> Niche {
    let (mut first, mut last) = (Niche::default(), Niche::default());
    for gap in niches {
        if gap.count > first.count {
            (first, last) = (gap, gap);
            continue;
        }
        if gap.count < first.count || gap.count == 0 {
            continue;
        }
        // Equal offsets go to the later one, as `last_best` does.
        if gap.offset <= first.offset {
            first = gap;
        }
        if gap.offset >= last.offset {
            last = gap;
        }
    }
    if first.offset > 0 && size - (first.offset + first.size) < last.offset {
        last
    } else {
        first
    }
}

/// The smaller plan, or else the one that leaves the larger niche.
fn best_plan(cases: &[Case]) -> Option<Plan> {
    if cases.iter().filter(|c| c.is_present()).count() <= 1 {
        return with_no_tag(cases);
    }
    let (plain, other) = match (in_front(cases, tag_size(cases)), in_niche(cases)) {
        (Some(plain), Some(other)) => (plain, other),
        (plain, other) => return plain.or(other),
    };
    let is_better = other.size < plain.size
        || other.size == plain.size && plain.niche.count < other.niche.count;
    Some(if is_better { other } else { plain })
}

fn cases_align(cases: &[Case]) -> u64 {
    cases.iter().map(|c| c.align).max().unwrap_or(0).max(1)
}

fn with_no_tag(cases: &[Case]) -> Option<Plan> {
    let only = cases.iter().find(|c| c.is_present());
    let align = cases_align(cases);
    Some(Plan {
        size: round_up(cases.iter().map(|c| c.size).max().unwrap_or(0), align)?,
        align,
        starts: vec![0; cases.len()],
        tag: (0, 0),
        tags: vec![None; cases.len()],
        untagged: only.map(|c| c.index as u32),
        niche: only.map_or(Niche::default(), |c| c.niche),
    })
}

fn tag_size(cases: &[Case]) -> u64 {
    let first_align = |c: &Case| {
        let mut positions = (0..c.extents.len()).map(|p| c.order.get(p).map_or(p, |n| *n as usize));
        positions
            .find(|n| !takes_no_room(&c.extents[*n]))
            .map_or(32, |n| c.extents[n].align)
    };
    let room = cases.iter().map(first_align).min().unwrap_or(32).min(32);
    let used = cases
        .iter()
        .filter(|c| !c.has_no_values())
        .map(|c| c.discriminant);
    let narrowest = [1, 2, 4]
        .into_iter()
        .find(|s| fits_in(*s, used.clone()))
        .unwrap_or(8);
    if room <= 16 {
        narrowest.max(room.min(8))
    } else {
        narrowest
    }
}

fn in_front(cases: &[Case], size: u64) -> Option<Plan> {
    let align = size.max(cases_align(cases));
    let count = 1u128 << (size * 8);
    let number = |c: &Case| (c.discriminant as i128).rem_euclid(count as i128) as u64;
    let mut last = size;
    for case in cases {
        last = last.max(fields_end(
            &place(case.order, size, &case.extents)?,
            &case.extents,
        )?);
    }
    let used: Vec<u64> = cases
        .iter()
        .filter(|c| !c.has_no_values())
        .map(number)
        .collect();
    let (start, free) = longest_gap(count, &used);
    Some(Plan {
        size: round_up(last, align)?,
        align,
        starts: vec![size; cases.len()],
        tag: (0, size),
        tags: cases
            .iter()
            .map(|c| (!c.has_no_values()).then(|| number(c)))
            .collect(),
        untagged: None,
        niche: Niche {
            offset: 0,
            size,
            start,
            count: free,
        },
    })
}

fn longest_gap(count: u128, used: &[u64]) -> (u128, u128) {
    let Some(greatest) = used.iter().copied().max() else {
        return (1, count - 1);
    };
    let mut sorted = used.to_vec();
    sorted.sort_unstable();
    let mut best: Option<((u128, u128), u64)> = None;
    for n in used {
        let at = sorted
            .binary_search(n)
            .expect("the list is these numbers, sorted");
        let next = sorted[(at + 1) % sorted.len()] as u128;
        let free = (next + count - *n as u128 - 1) % count;
        let score = (free, (greatest as u128 + count - *n as u128 - 1) % count);
        // Of equal scores the last wins.
        if best.is_none_or(|(b, _)| score >= b) {
            best = Some((score, *n));
        }
    }
    let ((free, _), n) = best.expect("a number is used, since one is the greatest");
    ((n as u128 + 1) % count, free)
}

fn takes_the_end(gap: &Niche, wanted: u128) -> bool {
    let count = 1u128 << (gap.size * 8);
    let end = gap.start + gap.count;
    let (first_valid, last_valid) = (end % count, (gap.start + count - 1) % count);
    let from_zero = |n: u128| (n % count).min(count - n % count);
    if wanted == 1 && !(first_valid == 0 && last_valid == 1) {
        return from_zero(end - 1) <= from_zero(gap.start);
    }
    first_valid <= last_valid
        && if first_valid + last_valid < count {
            wanted <= first_valid
        } else {
            count < last_valid + wanted
        }
}

fn in_niche(cases: &[Case]) -> Option<Plan> {
    let most = cases.iter().map(|c| c.size).max()?;
    let host = cases.iter().rev().find(|c| c.size == most)?;
    let gap = host.niche;
    let guests = || {
        cases
            .iter()
            .filter(|c| c.is_present() && c.index != host.index)
            .map(|c| c.index)
    };
    let lowest = guests().min().unwrap_or(cases.len() as u64);
    let wanted = (guests().max().unwrap_or(0) + 1).saturating_sub(lowest) as u128;
    if wanted > gap.count {
        return None;
    }
    let left = gap.count - wanted;
    let at_end = takes_the_end(&gap, wanted);
    let first_tag = gap.start + if at_end { left } else { 0 };
    let align = cases_align(cases);
    let size = round_up(host.size, align)?;
    let start = |c: &Case| {
        if c.index == host.index || c.size <= gap.offset {
            Some(0)
        } else {
            round_up(gap.offset + gap.size, c.align)
        }
    };
    let starts = cases.iter().map(start).collect::<Option<Vec<u64>>>()?;
    let fits = |(c, start): (&Case, &u64)| start.checked_add(c.size).is_some_and(|end| end <= size);
    if !cases.iter().zip(&starts).all(fits) {
        return None;
    }
    let tag_of = |c: &Case| {
        let is_guest =
            c.index >= lowest && ((c.index - lowest) as u128) < wanted && c.index != host.index;
        is_guest
            .then(|| ((first_tag + (c.index - lowest) as u128) % (1u128 << (gap.size * 8))) as u64)
    };
    Some(Plan {
        size,
        align,
        starts,
        tag: (gap.offset, gap.size),
        tags: cases.iter().map(tag_of).collect(),
        untagged: Some(host.index as u32),
        niche: Niche {
            start: gap.start + if at_end { 0 } else { wanted },
            count: left,
            ..gap
        },
    })
}
