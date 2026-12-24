// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! From MIR to LLVM's textual IR. Each generic function is copied for each list of arguments.
//!
//! A local is a value in MIR, with no address. Here it is an `alloca`, which LLVM turns into registers
//! where it can. A scalar or a vector is read into an SSA value, and anything else is copied as bytes.
//! The meaning of each statement is in `logic/semantics/denotation/src`.
//!
//! What can't be translated refuses the whole program, with the name of each item that has it.
//!
//! Each thread has a [`Unit`] of its own. What an item becomes depends on the item alone, but for functions
//! that look for a table among all of a trait's.

use crate::arith::{T, U8};
use crate::body::Fun;
use crate::collect::{Found, Item, Reads, Start, Work};
use crate::debug::{Origin, own_mark};
use crate::facts::Fact;
use crate::file::Defined;
use crate::image::Image;
use crate::mir::{Constant, Constants, ItemId, Ty};
use crate::modules::{Leads, Placing, Record};
use crate::names::MAIN;
use crate::tables::Tables;
use crate::target::Target;
use crate::types::{C, Env, Interner, Known, Lack, Node, Parts, Program, Shared, Types, refused};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

/// How a type's values are held.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
    Empty,
    Value(T),
    Bytes,
}

/// A scalar that holds a part of a type's values.
#[derive(Clone, Debug)]
pub(crate) struct Leaf {
    /// Its offset
    pub(crate) at: u64,
    pub(crate) ty: String,
    /// What it has in each valid value of the type
    pub(crate) fact: Fact,
}

/// The scalars that hold all of a type's values, by their offsets.
pub(crate) type Leaves = Shared<Vec<Leaf>>;

/// How a type's values are passed and returned.
#[derive(Clone, Debug)]
pub(crate) enum Pass {
    Empty,
    Leaves(Leaves),
    /// One or two words.
    Words(u64),
    Pointer,
}

impl Pass {
    /// The type of a function's result that is returned this way.
    pub(crate) fn result_type(&self) -> String {
        match self {
            Pass::Empty | Pass::Pointer => "void".into(),
            Pass::Words(count) => words_type(*count),
            Pass::Leaves(leaves) => match &leaves[..] {
                [only] => only.ty.clone(),
                all => {
                    let types: Vec<&str> = all.iter().map(|leaf| leaf.ty.as_str()).collect();
                    format!("{{ {} }}", types.join(", "))
                }
            },
        }
    }

    /// The same, after the attributes of the result.
    pub(crate) fn told_result_type(&self) -> String {
        let ty = self.result_type();
        let attributes = match self {
            Pass::Leaves(leaves) => match &leaves[..] {
                [only] => only.fact.of_passed(&only.ty),
                // What is said of several is only that all are initialized.
                all if all.iter().all(|leaf| leaf.fact != Fact::Nothing) => {
                    Fact::Defined.of_passed(&ty)
                }
                _ => String::new(),
            },
            _ => String::new(),
        };
        if attributes.is_empty() {
            ty
        } else {
            format!("{attributes} {ty}")
        }
    }
}

/// The type of one or two words.
pub(crate) fn words_type(count: u64) -> String {
    if count == 1 {
        "i64".into()
    } else {
        format!("[{count} x i64]")
    }
}

/// The size of a leaf, or 0 for a vector.
pub(crate) fn leaf_size(ty: &str) -> u64 {
    match ty {
        "ptr" | "double" => 8,
        "float" => 4,
        _ => {
            ty.strip_prefix('i')
                .and_then(|bits| bits.parse::<u64>().ok())
                .unwrap_or(0)
                / 8
        }
    }
}

/// A function and all its generic arguments.
pub(crate) type Instance = (ItemId, Vec<C>);

/// A function's code.
pub(crate) struct Definition {
    pub(crate) result: String,
    /// The type of each parameter, with its attributes, and its name.
    pub(crate) parameters: Vec<(String, String)>,
    pub(crate) body: String,
    /// Where the body has code that is only for one of several tables.
    pub(crate) arms: Vec<Range<usize>>,
    /// Why the program is refused, unless only such code leads to this function.
    pub(crate) doubts: Vec<String>,
    /// It depends on which tables the program has.
    pub(crate) is_opener: bool,
    /// No call of it comes back.
    pub(crate) never_returns: bool,
    pub(crate) origin: Option<Origin>,
}

/// What one thread translates with.
pub(crate) struct Unit<'a> {
    pub(crate) types: Types<'a>,
    pub(crate) target: &'static Target,
    pub(crate) tables: Reads<'a>,
    /// What all threads have found so far.
    pub(crate) found: &'a Found,
    /// What this thread has found, and hasn't given to the others or translated yet.
    pub(crate) pending: RefCell<Vec<Work>>,
    /// What this thread has claimed besides functions, or seen that another has.
    pub(crate) claimed: RefCell<HashSet<Item>>,
    /// The symbols of the functions that this thread has come across.
    functions: RefCell<HashMap<Instance, Shared<str>>>,
    /// What the functions with these symbols take and give, unless a type of theirs has no layout.
    signatures: RefCell<HashMap<Shared<str>, Shared<Signature>>>,
    leaves: RefCell<HashMap<C, Option<Leaves>>>,
    /// How to declare what the item that is being translated uses of the runtime, of C and of LLVM.
    pub(crate) declared: RefCell<BTreeMap<String, String>>,
}

/// The types of a function's parameters and of its result.
pub(crate) struct Signature {
    pub(crate) parameters: Vec<C>,
    pub(crate) result: C,
}

/// The static that points to the program's arguments and environment. The runtime has it.
const INPUT_BOUNDS: ItemId = ItemId(2001);

/// How the paths of the functions start that each program has to define for `library/global`.
const ALLOCATOR: &str = "global::extern-";

/// The largest function that is inlined because it is marked `inline(always)`, in instructions. The official compiler's
/// limit is as many statements, `INSISTENT_SIZE` in `compiler/backend/passes/quick-specialize/src/policy.rt`. LLVM looks at what
/// a function has become once others were inlined into it.
pub const INSISTENT_SIZE: u32 = 256;

/// The same as LLVM counts, which is 5 for an instruction.
const INSISTENT_COST: u32 = INSISTENT_SIZE * 5;

/// From this size on, a constant that is all zeros is a variable for LLVM. It would put a constant into the file, where
/// zeros take as much room as anything else, so that a program with a few billions of them had a file of that size. For
/// zeros of a variable the file has only their number. In exchange nothing stops a wrong write to them, so smaller ones
/// stay constants.
const LARGE_ZEROS: u64 = 1 << 20;

/// What `malloc` aligns to, and so the most that every thread's copy of a thread local is aligned to. The
/// loader ignores what the variable itself asks for.
const THREAD_LOCAL_ALIGN: u64 = 16;

/// Whether an item with this path is of a closure. `compiler/elaborate/src/walk/functions.rt:542` names those, and no name in a
/// source has a hyphen.
fn is_closure(path: &str) -> bool {
    path.split("::").any(|part| part.starts_with("closure-"))
}

/// The address this many bytes into a global.
pub(crate) fn offset(symbol: &str, by: u64) -> String {
    if by == 0 {
        symbol.into()
    } else {
        format!("getelementptr (i8, ptr {symbol}, i64 {by})")
    }
}

impl<'a> Unit<'a> {
    pub(crate) fn new(
        program: &'a Program<'a>,
        interner: &'a Interner,
        found: &'a Found,
        target: &'static Target,
    ) -> Self {
        Unit {
            types: Types::new(program, interner),
            target,
            tables: Reads::new(found, Tables::default()),
            found,
            pending: RefCell::default(),
            claimed: RefCell::default(),
            functions: RefCell::default(),
            signatures: RefCell::default(),
            leaves: RefCell::default(),
            declared: RefCell::default(),
        }
    }

    /// Refuses the program for what this item has.
    pub(crate) fn refuse(&self, item: &str, why: &str) {
        self.found.refuse(item, why);
    }

    /// Says how a module that doesn't define this symbol declares it.
    pub(crate) fn declare(&self, symbol: impl Into<String>, line: String) {
        self.declared.borrow_mut().insert(symbol.into(), line);
    }

    /// Declares the function of the runtime that ends the program.
    pub(crate) fn declare_abort(&self) {
        let line = "declare void @rattle_abort(i32) cold noreturn nounwind nomerge";
        self.declare("@rattle_abort", line.into());
    }

    /// The function that the runtime calls. It is in the same module as the program's own.
    pub(crate) fn entry(&self, main: ItemId) -> Known<Record> {
        let found = self.types.program.functions.get(&main);
        let function = found
            .and_then(|it| it.function.as_ref())
            .expect("a program without a `main` is refused before this");
        let env = self.types.env(&function.generics, &[])?;
        let result = self
            .pass(self.types.resolve(&env, function.result)?)?
            .result_type();
        if !function.parameters.is_empty() || result != "i8" {
            return refused(
                "the function that a program starts with takes nothing and returns a u8",
            );
        }
        let symbol = self.function(main, Vec::new())?;
        let attributes = self.function_attributes();
        // This is from no source. If LLVM put the program's own into it, it would drop where that is from.
        let text = format!(
            "define i8 {MAIN}() {attributes} {{\n  %r = call i8 {symbol}() noinline\n  ret i8 %r\n}}\n\n"
        );
        let declaration = format!("declare i8 {MAIN}() nounwind");
        Ok(self.record(MAIN.into(), self.beside_start(), declaration, text))
    }

    /// The attributes of every function that has code.
    pub(crate) fn function_attributes(&self) -> String {
        let mut attributes = self.target.function_attributes();
        if let Some(sanitizer) = self.types.program.sanitizer {
            attributes = format!("sanitize_{} {attributes}", sanitizer.name());
        }
        if self.types.program.keeps_frames {
            attributes += " \"disable-tail-calls\"=\"true\"";
        }
        attributes
    }

    /// The place of what has no crate, which is where the program starts.
    pub(crate) fn beside_start(&self) -> Placing {
        match self.found.start {
            Start::Main(main) => self.place(main, self.function_hash(main, &[])),
            Start::Library(home) => Placing::Once { home, hash: 0 },
        }
    }

    /// The place of an item with this hash, of the crate that this other or the same item is of.
    pub(crate) fn place(&self, of: ItemId, hash: u64) -> Placing {
        let home = self.types.program.homes[&of];
        Placing::Once { home, hash }
    }

    /// What was just translated.
    pub(crate) fn record(
        &self,
        symbol: String,
        placing: Placing,
        declaration: String,
        text: String,
    ) -> Record {
        Record::new(symbol, placing, declaration, text, &self.declared.take())
    }

    /// A reason for the user, where it doesn't matter that the program is only refused when it runs.
    pub(crate) fn reason(&self, lack: Lack) -> String {
        match lack {
            Lack::TypeOverflow => "a type is too large or nests too deeply".into(),
            Lack::Misfit(why) | Lack::OtherType(why) | Lack::Refused(why) => why,
        }
    }

    // ---- How types are held and passed

    /// How a type's values are held.
    pub(crate) fn kind(&self, c: C) -> Known<Kind> {
        if self.types.layout(c)?.size == 0 {
            return Ok(Kind::Empty);
        }
        Ok(match *self.types.node(c) {
            Node::Scalar(s) => Kind::Value(T::one(s)),
            Node::Simd(lane, n) => match *self.types.node(lane) {
                Node::Scalar(s) => Kind::Value(T { s, n: Some(n) }),
                _ => return refused("a vector's lanes aren't scalars"),
            },
            _ => Kind::Bytes,
        })
    }

    /// The scalars that hold all of a type's values, or `None` if its variants disagree.
    pub(crate) fn leaves(&self, c: C) -> Known<Option<Leaves>> {
        if let Some(known) = self.leaves.borrow().get(&c) {
            return Ok(known.clone());
        }
        let found = self.find_leaves(c)?.map(Shared::new);
        self.leaves.borrow_mut().insert(c, found.clone());
        Ok(found)
    }

    fn find_leaves(&self, c: C) -> Known<Option<Vec<Leaf>>> {
        const MOST: usize = 4;
        let layout = self.types.layout(c)?;
        match self.kind(c)? {
            Kind::Empty => return Ok(Some(Vec::new())),
            Kind::Value(t) => {
                let (at, ty, fact) = (0, t.ll(), Fact::of(t));
                return Ok(Some(vec![Leaf { at, ty, fact }]));
            }
            Kind::Bytes => {}
        }
        let mut all: BTreeMap<u64, String> = BTreeMap::new();
        let mut add = |at: u64, ty: &str| {
            let own = all.entry(at).or_insert_with(|| ty.into());
            let is_same_size = leaf_size(own) == leaf_size(ty) && leaf_size(ty) != 0;
            let is_alike = own == ty || is_same_size;
            if own != ty && is_same_size {
                *own = format!("i{}", leaf_size(ty) * 8);
            }
            is_alike && all.len() <= MOST
        };
        match &layout.parts {
            Parts::None => {
                let Node::Uninit(inner) = *self.types.node(c) else {
                    return Ok(None);
                };
                // Padding counts here, since it may hold something.
                let covers = |leaves: &Leaves| {
                    leaves.iter().map(|leaf| leaf_size(&leaf.ty)).sum::<u64>() == layout.size
                };
                let unknown = |leaf: &Leaf| Leaf {
                    fact: Fact::Nothing,
                    ..leaf.clone()
                };
                return Ok(self
                    .leaves(inner)?
                    .filter(covers)
                    .map(|leaves| leaves.iter().map(unknown).collect()));
            }
            Parts::Elements(ty, size, count) => {
                let Some(inner) = self.leaves(*ty)?.filter(|_| *count <= MOST as u64) else {
                    return Ok(None);
                };
                for index in 0..*count {
                    if !inner
                        .iter()
                        .all(|leaf| add(index * size + leaf.at, &leaf.ty))
                    {
                        return Ok(None);
                    }
                }
            }
            Parts::Variants(variants) => {
                for (at, ty) in variants.iter().flatten() {
                    let Some(inner) = self.leaves(*ty)? else {
                        return Ok(None);
                    };
                    if !inner.iter().all(|leaf| add(at + leaf.at, &leaf.ty)) {
                        return Ok(None);
                    }
                }
                let (at, size) = layout.tag;
                if size > 0 {
                    // A tag in a pointer's niche leaves it a pointer.
                    let own = all.entry(at).or_insert_with(|| format!("i{}", size * 8));
                    if leaf_size(own) != size {
                        return Ok(None);
                    }
                }
            }
        }
        let mut leaves = Vec::new();
        for (at, ty) in all {
            let fact = self.fact_at(c, at, &ty)?;
            leaves.push(Leaf { at, ty, fact });
        }
        let is_before =
            |w: &[Leaf]| leaf_size(&w[0].ty) != 0 && w[0].at + leaf_size(&w[0].ty) <= w[1].at;
        let are_apart = leaves.windows(2).all(is_before);
        Ok((are_apart && leaves.len() <= MOST).then_some(leaves))
    }

    /// What every valid value of a type has in the leaf of this type at this offset.
    fn fact_at(&self, c: C, at: u64, ty: &str) -> Known<Fact> {
        let layout = self.types.layout(c)?;
        let within = |start: u64, field: C| -> Known<Option<Fact>> {
            let Some(leaves) = self.leaves(field)? else {
                return Ok(None);
            };
            let is_it = |leaf: &&Leaf| {
                start + leaf.at == at && (leaf.ty == ty || leaf_size(&leaf.ty) == leaf_size(ty))
            };
            Ok(leaves.iter().find(is_it).map(|leaf| leaf.fact))
        };
        let variants = match &layout.parts {
            Parts::None => return Ok(Fact::Nothing),
            Parts::Elements(element, size, _) => {
                return Ok(within(at - at % size, *element)?.unwrap_or(Fact::Nothing));
            }
            Parts::Variants(variants) => variants,
        };
        if let Some((first, last)) = layout.valid {
            return Ok(Fact::Numbers(first, last));
        }
        let mut known = None;
        for (index, fields) in variants.iter().enumerate() {
            let mut own = Fact::Nothing;
            let mut has_values = true;
            for (start, field) in fields {
                has_values &= self.types.layout(*field)?.inhabited;
                own = within(*start, *field)?.unwrap_or(own);
            }
            if let Some(Some(tag)) = layout.tags.get(index).filter(|_| layout.tag.0 == at) {
                own = Fact::Numbers(*tag, *tag);
            }
            if has_values {
                known = Some(known.map_or(own, |known: Fact| known.or(own)));
            }
        }
        Ok(known.unwrap_or(Fact::Nothing))
    }

    /// How a type's values are passed and returned.
    pub(crate) fn pass(&self, c: C) -> Known<Pass> {
        let size = self.types.layout(c)?.size;
        if size == 0 {
            return Ok(Pass::Empty);
        }
        Ok(match self.leaves(c)? {
            Some(leaves) => Pass::Leaves(leaves),
            None if size <= 16 => Pass::Words(size.div_ceil(8)),
            None => Pass::Pointer,
        })
    }

    // ---- Functions

    /// The symbol of a function for these generic arguments. The first call for them has it translated.
    pub(crate) fn function(&self, id: ItemId, args: Vec<C>) -> Known<Shared<str>> {
        let instance = (id, args);
        if let Some(symbol) = self.functions.borrow().get(&instance) {
            return Ok(symbol.clone());
        }
        let Some(found) = self.types.program.functions.get(&id) else {
            let name = self.types.program.name(id);
            let why = if name.starts_with(ALLOCATOR) {
                ". It is a part of the allocator, and this program has none. A crate that uses `std` gets one if it has a \
                 `main`, and a library names its own with `#[global_allocator]`"
            } else {
                ""
            };
            return refused(format!("no body is given for `{name}`{why}"));
        };
        let hash = self.function_hash(id, &instance.1);
        self.claim_first(hash, Item::Function(instance.clone()));
        let symbol: Shared<str> = self.function_symbol(id, hash).into();
        if let Ok(signature) = self.signature(found, &instance.1) {
            self.signatures
                .borrow_mut()
                .insert(symbol.clone(), Shared::new(signature));
        }
        self.functions.borrow_mut().insert(instance, symbol.clone());
        Ok(symbol)
    }

    fn signature(&self, found: &'a Defined, args: &[C]) -> Known<Signature> {
        let function = found
            .function
            .as_ref()
            .expect("a program's functions have bodies");
        let env = self.types.env(&function.generics, args)?;
        let resolve = |ty: &Ty| self.types.resolve(&env, *ty);
        Ok(Signature {
            parameters: function
                .parameters
                .iter()
                .map(resolve)
                .collect::<Known<_>>()?,
            result: resolve(&function.result)?,
        })
    }

    /// What the function with this symbol takes and gives, if that is known.
    pub(crate) fn signature_of(&self, symbol: &str) -> Option<Shared<Signature>> {
        self.signatures.borrow().get(symbol).cloned()
    }

    /// Translates a function. Also gives whether it depends on which tables the program has.
    pub(crate) fn define(&self, (id, args): &Instance) -> (Record, bool) {
        let hash = self.function_hash(*id, args);
        let symbol = self.function_symbol(*id, hash);
        let found = self.types.program.functions[id];
        let mut attributes = self.function_attributes();
        match (found.inline, found.insistent) {
            // LLVM's own `alwaysinline` has no limit. Functions that call each other then grow into copies of
            // copies, since each module has them all.
            (true, true) => {
                write!(
                    attributes,
                    " inlinehint \"function-inline-threshold\"=\"{INSISTENT_COST}\""
                )
                .expect("a string takes any text");
            }
            (true, false) => attributes += " inlinehint",
            (false, true) => attributes += " noinline",
            (false, false) => {}
        }
        if found.cold {
            attributes += " cold";
        }
        let definition = Fun::translate(self, found, args);
        let is_opener = definition.is_opener;
        // A closure is only known to the function that is given it, which is often another crate's. A development build
        // inlines nothing across modules. So as in rustc, whatever uses a closure has it beside itself.
        let is_copied = found.inline || is_closure(&found.name) && !found.insistent;
        // The linker keeps one of the copies, so that the function still has one address.
        let (linkage, placing) = if is_copied {
            ("linkonce_odr hidden ", Placing::WhereUsed)
        } else {
            ("hidden ", self.place(*id, hash))
        };
        let record = self.record_function(symbol, placing, linkage, &attributes, definition);
        (record, is_opener)
    }

    /// What was just translated of a function. Its linkage has a space after it, unless every file may use it.
    pub(crate) fn record_function(
        &self,
        symbol: String,
        placing: Placing,
        linkage: &str,
        attributes: &str,
        definition: Definition,
    ) -> Record {
        let Definition {
            result,
            parameters,
            body,
            arms,
            doubts,
            never_returns,
            origin,
            ..
        } = definition;
        let leads = Leads::of(&body, &arms, doubts);
        // Such a call is where a crash report says that the program ended. If LLVM made one of several, nobody could tell
        // which it was.
        let own = if never_returns { " nomerge" } else { "" };
        let seen = if linkage.ends_with("hidden ") {
            "hidden "
        } else {
            ""
        };
        let types: Vec<&str> = parameters.iter().map(|it| it.0.as_str()).collect();
        let types = types.join(", ");
        let declaration = format!("declare {seen}{result} {symbol}({types}) nounwind{own}");
        let parameters: Vec<String> = parameters
            .iter()
            .map(|it| format!("{} {}", it.0, it.1))
            .collect();
        let (parameters, mark) = (parameters.join(", "), own_mark(origin.as_ref()));
        let text = format!(
            "define {linkage}{result} {symbol}({parameters}) {attributes}{own}{mark} {{\n{body}}}\n\n"
        );
        let mut record = self.record(symbol, placing, declaration, text);
        record.origin = origin;
        record.leads = leads;
        record
    }

    // ---- Statics

    /// The address of a static.
    pub(crate) fn static_pointer(&self, id: ItemId) -> Known<String> {
        if id == INPUT_BOUNDS {
            let symbol = "@rattle_input_bounds";
            self.declare(symbol, format!("{symbol} = external global [48 x i8]"));
            return Ok(symbol.into());
        }
        let Some(found) = self.types.program.statics.get(&id) else {
            return refused(format!(
                "no static is declared as {}",
                self.types.program.name(id)
            ));
        };
        match self.code_of_static(found)? {
            Some(code) => Ok(code),
            None => Ok(self.static_symbol(id)),
        }
    }

    /// The size and alignment of a static or a thread local. A type with no layout has no meaning there, not
    /// even that of an abort, since nothing runs that could abort.
    fn variable_extent(&self, env: &Env<'a>, ty: Ty) -> Known<(u64, u64)> {
        let layout = self
            .types
            .resolve(env, ty)
            .and_then(|c| self.types.layout(c));
        let layout = layout.map_err(|lack| Lack::Refused(self.reason(lack)))?;
        if layout.size.max(layout.align) > self.target.max_image {
            let (size, align) = (layout.size, layout.align);
            return refused(format!(
                "a variable can't have {size} bytes that are aligned to {align}"
            ));
        }
        Ok((layout.size, layout.align))
    }

    pub(crate) fn define_static(&self, id: ItemId) -> Known<Record> {
        let found = self.types.program.statics[&id];
        let symbol = self.static_symbol(id);
        let env = self.types.env_of(&found.terms);
        let (size, align) = self.variable_extent(&env, found.ty)?;
        if align > self.target.max_variable_align {
            return refused(format!(
                "the linker can't align a variable to {align} bytes"
            ));
        }
        let mut image = Image::new(size);
        let own = self.types.resolve(&env, found.ty)?;
        self.fill(&mut image, 0, &env, own, &found.initial)?;
        let is_large = size >= LARGE_ZEROS && image.is_zero();
        let what = if found.writable || is_large {
            "global"
        } else {
            "constant"
        };
        let declaration = format!("{symbol} = external hidden {what} [{size} x i8], align {align}");
        let text = format!(
            "{symbol} = hidden {what} {}, align {align}\n",
            image.print()
        );
        let placing = self.place(id, self.static_hash(id));
        Ok(self.record(symbol, placing, declaration, text))
    }

    /// Puts a constant where a value of this type is wanted.
    fn fill(
        &self,
        image: &mut Image,
        at: u64,
        env: &Env<'a>,
        wanted: C,
        constant: &Constant,
    ) -> Known<()> {
        let layout_of = |ty: Ty| {
            let own = self.types.resolve(env, ty)?;
            self.types.check_alike(wanted, own)?;
            self.types.layout(own)
        };
        let check_pointer = || {
            if self.types.is_pointer(wanted) {
                return Ok(());
            }
            let name = self.types.name(wanted);
            refused(format!("a constant is an address, but `{name}` is wanted"))
        };
        let has_count = |given: u64, declared: Option<u64>| match declared {
            Some(count) if count == given => Ok(()),
            _ => refused(format!(
                "a constant has {given} fields, which isn't what its type has"
            )),
        };
        match constant {
            Constant::Scalar(ty, bits) => {
                let size = layout_of(*ty)?.size;
                self.types.check_constant(wanted, *bits)?;
                match *self.types.node(wanted) {
                    // It is uninitialized, and has no bytes to give.
                    Node::Uninit(_) => Ok(()),
                    _ => image.put(at, size, *bits),
                }
            }
            Constant::Aggregate(ty, variant, fields) => {
                let layout = layout_of(*ty)?;
                let place = |index: usize| {
                    let (by, ty) = layout.field(*variant, index as u64)?;
                    Ok((at + by, ty))
                };
                match fields {
                    Constants::Bytes(bytes) => {
                        has_count(bytes.len() as u64, layout.field_count(*variant))?;
                        for (index, byte) in bytes.iter().enumerate() {
                            let (at, ty) = place(index)?;
                            self.types.check_alike(ty, self.types.scalar(U8))?;
                            image.put(at, 1, u128::from(*byte))?;
                        }
                    }
                    Constants::Each(all) => {
                        has_count(all.len() as u64, layout.field_count(*variant))?;
                        for (index, field) in all.iter().enumerate() {
                            let (at, ty) = place(index)?;
                            self.fill(image, at, env, ty, field)?;
                        }
                    }
                }
                match layout.tags.get(*variant as usize) {
                    Some(Some(tag)) => image.put(at + layout.tag.0, layout.tag.1, u128::from(*tag)),
                    _ => Ok(()),
                }
            }
            Constant::Function(id, args) => {
                check_pointer()?;
                let args = args.iter().map(|index| self.types.lookup(env, *index));
                let symbol = self.function(*id, args.collect::<Known<_>>()?)?;
                image.put_pointer(at, symbol.to_string())
            }
            Constant::Table(index) => {
                check_pointer()?;
                image.put_pointer(at, self.table(self.types.lookup(env, *index)?)?)
            }
            Constant::Static(id, by) => {
                check_pointer()?;
                image.put_pointer(at, offset(&self.static_pointer(*id)?, *by))
            }
            Constant::Repeat(ty, count, element) => {
                let layout = layout_of(*ty)?;
                has_count(*count, layout.field_count(0))?;
                let Parts::Elements(ty, size, count) = layout.parts else {
                    return refused("a constant repeats a value in what isn't an array");
                };
                if layout.size == 0 {
                    return Ok(());
                }
                // There may be billions of them, so only one is looked at.
                let mut one = Image::new(size);
                match element {
                    Constants::Bytes(bytes) if bytes.len() == 1 => {
                        self.types.check_alike(ty, self.types.scalar(U8))?;
                        one.put(0, 1, u128::from(bytes[0]))?;
                    }
                    Constants::Each(all) if all.len() == 1 => {
                        self.fill(&mut one, 0, env, ty, &all[0])?
                    }
                    _ => return refused("a constant repeats what isn't one value"),
                }
                image.repeat(at, &one, count)
            }
        }
    }

    /// A thread local's symbol, and what its address in a thread has to be rounded up to.
    pub(crate) fn thread_local(&self, id: ItemId) -> Known<(String, Option<u64>)> {
        let Some(found) = self.types.program.locals.get(&id) else {
            return refused(format!(
                "no thread local is declared as {}",
                self.types.program.name(id)
            ));
        };
        let (_, align) = self.variable_extent(&self.types.env_of(&found.terms), found.ty)?;
        Ok((
            self.thread_local_symbol(id),
            (align > THREAD_LOCAL_ALIGN).then_some(align),
        ))
    }

    /// The size and alignment of a thread local as macOS knows it. One that has to be rounded up has room for that.
    pub(crate) fn thread_local_extent(&self, id: ItemId) -> (u64, u64) {
        let found = self.types.program.locals[&id];
        let extent = self.variable_extent(&self.types.env_of(&found.terms), found.ty);
        let (size, align) = extent.expect("this was known when it was first used");
        let own = align.min(THREAD_LOCAL_ALIGN);
        ((size + align - own).max(1), own)
    }

    pub(crate) fn define_thread_local(&self, id: ItemId) -> Record {
        let (symbol, (size, own)) = (self.thread_local_symbol(id), self.thread_local_extent(id));
        let ty = format!("thread_local global [{size} x i8]");
        let declaration = format!("{symbol} = external hidden {ty}, align {own}");
        let text = format!("{symbol} = hidden {ty} zeroinitializer, align {own}\n");
        let placing = self.place(id, self.thread_local_hash(id));
        self.record(symbol, placing, declaration, text)
    }
}
