//! From MIR to LLVM's textual IR. Each generic function is copied for each list of arguments.
//!
//! A local is a value in MIR, with no address. Here it is an `alloca`, which LLVM turns into registers
//! where it can. A scalar or a vector is read into an SSA value, and anything else is copied as bytes.
//! The meaning of each statement is in `logic/semantics/denotation/src`.

use crate::arith::{T, U32, U64, constant, ll};
use crate::mir::*;
use crate::types::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;

/// How a type's values are held.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Empty, Value(T), Bytes }

#[derive(Clone, Debug)]
pub enum V { Empty, Value(String), Bytes(String) }

#[derive(Clone, Debug)]
pub struct Val { pub c: C, pub v: V }

/// How a type's values are passed and returned.
#[derive(Clone, Debug)]
pub enum Pass {
    Empty,
    /// Its scalars, by their offsets.
    Leaves(Rc<Vec<(u64, String)>>),
    /// One or two words.
    Words(u64),
    Pointer,
}

pub type Instance = (ItemId, Vec<C>);

/// One module, which has the whole program.
pub struct Unit<'a> {
    pub types: Types<'a>,
    instances: RefCell<HashMap<Instance, Rc<str>>>,
    pending: RefCell<Vec<Instance>>,
    /// The sizes and alignments that tables point to.
    layouts: RefCell<BTreeSet<String>>,
    intrinsics: RefCell<BTreeSet<String>>,
    tables: RefCell<HashMap<C, usize>>,
    table_list: RefCell<Vec<C>>,
    /// The methods and parts that are read from a table at run time.
    used_methods: RefCell<BTreeSet<(ItemId, u32)>>,
    used_parts: RefCell<BTreeSet<u32>>,
    statics: RefCell<HashSet<ItemId>>,
    static_list: RefCell<Vec<ItemId>>,
    locals: RefCell<BTreeSet<ItemId>>,
    leaves: RefCell<HashMap<C, Option<Rc<Vec<(u64, String)>>>>>,
    pub problems: RefCell<BTreeMap<String, usize>>,
    supported_calls: HashSet<&'static str>,
    /// How another module would declare each symbol.
    declared: RefCell<HashMap<String, String>>,
    /// The functions that look for a table among all of a trait's, each with how many tables there were when it
    /// was compiled. A new table has it compiled again.
    openers: RefCell<BTreeMap<Instance, (usize, String)>>,
    /// `internal` for a program in one module, and otherwise `hidden`.
    linkage: &'static str,
}

pub const RUNTIME: &str = include_str!("runtime.c");

/// The static that points to the program's arguments and environment.
const INPUT_BOUNDS: ItemId = ItemId(2001);

fn quoted(name: &str) -> String {
    let mut out = String::from("@\"");
    for c in name.chars().take(400) { if c == '"' || c == '\\' || !c.is_ascii() { out.push('_') } else { out.push(c) } }
    out.push('"');
    out
}

/// The name of the Rust function behind an import, by the import's path. It is what `rattle shims` gives,
/// without the hash of the function's definition.
fn shim(path: &str) -> String {
    let mut out = String::from("rattle_shim_");
    for b in path.bytes() { if b.is_ascii_alphanumeric() { out.push(b as char) } else { write!(out, "_{b:02x}").unwrap() } }
    out
}

/// Every global that some text names.
fn symbols_in(text: &str) -> HashSet<&str> {
    let (bytes, mut found, mut at) = (text.as_bytes(), HashSet::new(), 0);
    while let Some(next) = text[at..].find('@') {
        let start = at + next;
        let mut end = start + 1;
        if bytes.get(end) == Some(&b'"') {
            end += 1;
            while end < bytes.len() && bytes[end] != b'"' { end += 1; }
            end = (end + 1).min(bytes.len());
        } else {
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || b"._$".contains(&bytes[end])) { end += 1; }
        }
        found.insert(&text[start..end]);
        at = end;
    }
    found
}
fn defined_in(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    for line in text.lines() {
        let is_definition = line.starts_with("define ") || line.starts_with('@');
        if !is_definition { continue; }
        let rest = &line[line.find('@').unwrap()..];
        let end = if rest[1..].starts_with('"') { 2 + rest[2..].find('"').unwrap() + 1 } else { rest.find(['(', ' ']).unwrap() };
        all.push(rest[..end].to_string());
    }
    all
}

/// Bytes with pointers among them, as an initial value.
struct Image { bytes: Vec<u8>, pointers: BTreeMap<u64, String> }

impl Image {
    fn put(&mut self, at: u64, size: u64, bits: u128) {
        self.bytes[at as usize..(at + size) as usize].copy_from_slice(&bits.to_le_bytes()[..size as usize]);
    }
    /// Its type and its value, which is packed.
    fn print(&self) -> String {
        let (mut types, mut values) = (Vec::new(), Vec::new());
        let mut at = 0;
        for (next, symbol) in self.pointers.iter().map(|(p, s)| (*p as usize, Some(s))).chain([(self.bytes.len(), None)]) {
            if next > at {
                let bytes = &self.bytes[at..next];
                types.push(format!("[{} x i8]", bytes.len()));
                values.push(if bytes.iter().all(|b| *b == 0) { "zeroinitializer".into() } else {
                    let mut s = String::from("c\"");
                    for b in bytes {
                        if (32..127).contains(b) && *b != b'"' && *b != b'\\' { s.push(*b as char) } else { write!(s, "\\{b:02X}").unwrap() }
                    }
                    s + "\""
                });
            }
            if let Some(symbol) = symbol { types.push("ptr".into()); values.push(symbol.clone()); at = next + 8; }
        }
        let both: Vec<String> = types.iter().zip(&values).map(|(t, v)| format!("{t} {v}")).collect();
        format!("<{{ {} }}> <{{ {} }}>", types.join(", "), both.join(", "))
    }
}

fn offset(symbol: &str, by: u64) -> String {
    if by == 0 { symbol.into() } else { format!("getelementptr (i8, ptr {symbol}, i64 {by})") }
}

impl<'a> Unit<'a> {
    pub fn new(program: &'a Program<'a>, is_split: bool) -> Self {
        Unit {
            declared: RefCell::default(), openers: RefCell::default(), linkage: if is_split { "hidden" } else { "internal" },
            types: Types::new(program), instances: RefCell::default(), pending: RefCell::default(), layouts: RefCell::default(),
            intrinsics: RefCell::default(), tables: RefCell::default(), table_list: RefCell::default(), used_methods: RefCell::default(),
            used_parts: RefCell::default(), statics: RefCell::default(), static_list: RefCell::default(), locals: RefCell::default(),
            leaves: RefCell::default(), problems: RefCell::default(),
            supported_calls: RUNTIME.split("CALL(").skip(1).filter_map(|s| s.split([',', ')']).next()).collect(),
        }
    }

    pub fn problem(&self, what: String) { *self.problems.borrow_mut().entry(what).or_default() += 1; }

    /// The whole program, from this function on, in modules of about this many bytes. The first has the data.
    pub fn compile(&self, main: ItemId, most: usize) -> Vec<String> {
        let mut data = String::new();
        let main = self.function(main, Vec::new());
        let mut functions = vec![format!("define i8 @rattle_main() nounwind {{\n  %r = call i8 {main}()\n  ret i8 %r\n}}\n\n")];
        let mut statics_done = 0;
        loop {
            let next = self.pending.borrow_mut().pop();
            if let Some((id, args)) = next {
                if functions.last().unwrap().len() > most { functions.push(String::new()); }
                self.define(functions.last_mut().unwrap(), id, args);
                continue;
            }
            let next = self.static_list.borrow().get(statics_done).copied();
            if let Some(id) = next { self.define_static(&mut data, id); statics_done += 1; continue; }
            self.fill_tables();
            let count = self.table_list.borrow().len();
            let old = self.openers.borrow().iter().find(|(_, o)| o.0 != count).map(|(i, _)| i.clone());
            if let Some((id, args)) = old { self.define(&mut String::new(), id, args); continue; }
            if self.pending.borrow().is_empty() && self.static_list.borrow().len() == statics_done { break; }
        }
        for (_, text) in self.openers.borrow().values() { functions.last_mut().unwrap().push_str(text); }
        self.define_tables(&mut data);
        for id in self.locals.borrow().iter() { self.define_thread_local(&mut data, *id); }
        for line in self.layouts.borrow().iter() { writeln!(data, "{line}").unwrap(); }

        let mut declared = self.declared.borrow_mut();
        for line in self.intrinsics.borrow().iter() {
            let at = line.find('@').unwrap();
            declared.insert(line[at..at + line[at..].find('(').unwrap()].into(), line.clone());
        }
        declared.insert("@rattle_abort".into(), "declare void @rattle_abort(i32) cold noreturn nounwind".into());
        let mut modules = functions;
        if self.linkage == "internal" { modules[0].push_str(&data); } else { modules.insert(0, data); }
        for text in &mut modules {
            let mut wanted = BTreeSet::new();
            for symbol in symbols_in(text) { if let Some(line) = declared.get(symbol) { wanted.insert((symbol.to_string(), line.clone())); } }
            for symbol in defined_in(text) { wanted.retain(|w| w.0 != symbol); }
            let mut head = String::from("target triple = \"arm64-apple-macosx14.4.0\"\n\n");
            for (_, line) in wanted { head += &line; head.push('\n'); }
            text.insert_str(0, &(head + "\n"));
        }
        modules
    }

    // ---- How types are held and passed

    pub fn kind(&self, c: C) -> Option<Kind> {
        if self.types.layout(c)?.size == 0 { return Some(Kind::Empty); }
        Some(match *self.types.node(c) {
            Node::Scalar(s) => Kind::Value(T::one(s)),
            Node::Simd(lane, n) => { let Node::Scalar(s) = *self.types.node(lane) else { return None }; Kind::Value(T { s, n: Some(n) }) }
            _ => Kind::Bytes,
        })
    }

    /// The scalars that hold all of a type's values, or `None` if its variants disagree.
    fn leaves(&self, c: C) -> Option<Rc<Vec<(u64, String)>>> {
        if let Some(known) = self.leaves.borrow().get(&c) { return known.clone(); }
        let found = self.find_leaves(c).map(Rc::new);
        self.leaves.borrow_mut().insert(c, found.clone());
        found
    }

    fn find_leaves(&self, c: C) -> Option<Vec<(u64, String)>> {
        const MOST: usize = 4;
        let layout = self.types.layout(c)?;
        if layout.size == 0 { return Some(Vec::new()); }
        match self.kind(c)? { Kind::Value(t) => return Some(vec![(0, t.ll())]), _ => {} }
        let size_of = |ty: &str| match ty { "ptr" | "double" => 8, "float" => 4, t if t.starts_with('i') => t[1..].parse::<u64>().unwrap() / 8, _ => 0 };
        let mut all: BTreeMap<u64, String> = BTreeMap::new();
        let mut add = |at: u64, ty: &str| -> Option<()> {
            match all.get_mut(&at) {
                None => { all.insert(at, ty.into()); }
                Some(own) if own == ty => {}
                Some(own) if size_of(own) == size_of(ty) && size_of(ty) != 0 => *own = format!("i{}", size_of(ty) * 8),
                Some(_) => return None,
            }
            (all.len() <= MOST).then_some(())
        };
        match &layout.parts {
            Parts::None => {
                let Node::Uninit(inner) = *self.types.node(c) else { return None };
                // Padding counts here, since it may hold something.
                let leaves = self.leaves(inner)?;
                let covered: u64 = leaves.iter().map(|l| size_of(&l.1)).sum();
                return (covered == layout.size).then(|| leaves.to_vec());
            }
            Parts::Elements(ty, size, count) => {
                let inner = self.leaves(*ty)?;
                if inner.len() as u64 * count > MOST as u64 { return None; }
                for i in 0..*count { for (at, ty) in inner.iter() { add(i * size + at, ty)?; } }
            }
            Parts::Variants(variants) => {
                for fields in variants { for (at, ty) in fields { for (inner, ty) in self.leaves(*ty)?.iter() { add(at + inner, ty)?; } } }
                if layout.tag.1 > 0 {
                    // A tag in a pointer's niche leaves it a pointer.
                    let (at, size) = layout.tag;
                    match all.get(&at) { Some(own) if size_of(own) == size => {} Some(_) => return None, None => { all.insert(at, format!("i{}", size * 8)); } }
                }
            }
        }
        let leaves: Vec<(u64, String)> = all.into_iter().collect();
        let disjoint = leaves.windows(2).all(|w| size_of(&w[0].1) != 0 && w[0].0 + size_of(&w[0].1) <= w[1].0);
        (disjoint && leaves.len() <= MOST).then_some(leaves)
    }

    pub fn pass(&self, c: C) -> Option<Pass> {
        let size = self.types.layout(c)?.size;
        if size == 0 { return Some(Pass::Empty); }
        if let Some(leaves) = self.leaves(c) { return Some(Pass::Leaves(leaves)); }
        Some(if size <= 16 { Pass::Words(size.div_ceil(8)) } else { Pass::Pointer })
    }

    fn result_type(pass: &Pass) -> String {
        match pass {
            Pass::Empty | Pass::Pointer => "void".into(),
            Pass::Words(1) => "i64".into(),
            Pass::Words(n) => format!("[{n} x i64]"),
            Pass::Leaves(l) if l.len() == 1 => l[0].1.clone(),
            Pass::Leaves(l) => format!("{{ {} }}", l.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join(", ")),
        }
    }

    // ---- Symbols

    pub fn function(&self, id: ItemId, args: Vec<C>) -> Rc<str> {
        let key = (id, args);
        if let Some(s) = self.instances.borrow().get(&key) { return s.clone(); }
        let name = self.types.program.names.get(&id).map_or_else(|| format!("{id:?}"), |n| n.to_string());
        let symbol: Rc<str> = if self.types.program.functions.contains_key(&id) {
            self.pending.borrow_mut().push(key.clone());
            quoted(&format!("{name}.{}", self.instances.borrow().len())).into()
        } else {
            let name = self.types.program.foreign.get(&id).map_or(name, |n| n.to_string());
            match name.strip_suffix("::adapter") {
                Some(path) => format!("@{}", shim(path)).into(),
                None => { self.problem(format!("no body for {name}")); quoted(&name).into() }
            }
        };
        self.instances.borrow_mut().insert(key, symbol.clone());
        symbol
    }

    fn static_symbol(&self, id: ItemId) -> String {
        if id == INPUT_BOUNDS {
            self.declared.borrow_mut().insert("@rattle_input_bounds".into(), "@rattle_input_bounds = external global [48 x i8]".into());
            return "@rattle_input_bounds".into();
        }
        if self.statics.borrow_mut().insert(id) { self.static_list.borrow_mut().push(id); }
        quoted(&format!("static.{:016x}", id.0))
    }

    /// Parts lie below a table's address, the last of them first, and methods from there on.
    fn table(&self, witness: C) -> String {
        let count = self.tables.borrow().len();
        let index = *self.tables.borrow_mut().entry(witness).or_insert(count);
        if index == count { self.table_list.borrow_mut().push(witness); }
        let parts = self.types.impl_of(witness).map_or(0, |(i, _)| i.parts.len());
        offset(&format!("@table.{index}"), parts as u64 * 8)
    }

    /// Every table of this trait so far.
    fn tables_of(&self, trait_id: ItemId) -> Vec<C> {
        self.table_list.borrow().iter().copied().filter(|w| self.types.impl_of(*w).is_some_and(|(i, _)| i.trait_id == trait_id)).collect()
    }

    /// Makes what the methods and parts that are read from tables need.
    fn fill_tables(&self) {
        let mut at = 0;
        loop {
            let next = self.table_list.borrow().get(at).copied();
            let Some(witness) = next else { break };
            at += 1;
            self.table_entries(witness);
        }
    }

    fn table_entries(&self, witness: C) -> Vec<String> {
        let Some((found, _)) = self.types.impl_of(witness) else { return Vec::new() };
        let mut entries = Vec::new();
        for index in (0..found.parts.len() as u32).rev() {
            let part = self.used_parts.borrow().contains(&index).then(|| self.types.part(witness, index)).flatten();
            entries.push(match part.map(|p| (p, self.types.node(p))) {
                None => "null".into(),
                Some((p, node)) => match &*node {
                    Node::Witness(..) => self.table(p),
                    Node::Const(_) => "null".into(),
                    _ => match self.types.layout(p) {
                        Some(l) => {
                            let symbol = format!("@layout.{}.{}", l.size, l.align);
                            self.layouts.borrow_mut().insert(format!("{symbol} = private constant [2 x i64] [i64 {}, i64 {}]", l.size, l.align));
                            symbol
                        }
                        None => "null".into(),
                    },
                },
            });
        }
        for index in 0..found.methods.len() as u32 {
            let is_used = self.used_methods.borrow().contains(&(found.trait_id, index));
            let method = is_used.then(|| self.types.method(witness, found.trait_id, index, &[])).flatten();
            entries.push(match method {
                Some((id, args)) if self.types.program.functions.get(&id).is_none_or(|f| f.function.as_ref().unwrap().generics.parameter_count as usize == args.len()) => self.function(id, args).to_string(),
                _ => "null".into(),
            });
        }
        entries
    }

    fn define_tables(&self, out: &mut String) {
        for (index, witness) in self.table_list.borrow().clone().into_iter().enumerate() {
            let entries = self.table_entries(witness);
            // An empty table still needs an address of its own.
            let size = entries.len().max(1);
            let list = if entries.is_empty() { "ptr null".into() } else { entries.iter().map(|e| format!("ptr {e}")).collect::<Vec<_>>().join(", ") };
            self.declared.borrow_mut().insert(format!("@table.{index}"), format!("@table.{index} = external hidden constant [{size} x ptr]"));
            writeln!(out, "@table.{index} = {} constant [{size} x ptr] [{list}], align 8", self.linkage).unwrap();
        }
    }

    // ---- Statics

    fn constants_env(terms: &[Term]) -> Env<'static> {
        let generics: &'static Generics = Box::leak(Box::new(Generics { parameter_count: 0, terms: terms.to_vec() }));
        Env::new(generics, &[]).unwrap()
    }

    fn define_static(&self, out: &mut String, id: ItemId) {
        let symbol = self.static_symbol(id);
        let Some(found) = self.types.program.statics.get(&id) else {
            self.problem(format!("no static {id:?}"));
            writeln!(out, "{symbol} = external global i8").unwrap();
            return;
        };
        let env = Self::constants_env(&found.terms);
        let layout = self.types.resolve(&env, found.ty).and_then(|c| self.types.layout(c));
        let Some(layout) = layout else { self.problem(format!("no layout for static {id:?}")); return };
        let mut image = Image { bytes: vec![0; layout.size as usize], pointers: BTreeMap::new() };
        if self.fill(&mut image, 0, &env, &found.initial).is_none() { self.problem(format!("a bad constant in {}", self.types.program.names[&id])); }
        let what = if found.writable { "global" } else { "constant" };
        self.declared.borrow_mut().insert(symbol.clone(), format!("{symbol} = external hidden {what} [{} x i8], align {}", layout.size, layout.align));
        writeln!(out, "{symbol} = {} {what} {}, align {}", self.linkage, image.print(), layout.align).unwrap();
    }

    fn fill(&self, image: &mut Image, at: u64, env: &Env<'static>, constant: &Constant) -> Option<()> {
        match constant {
            Constant::Scalar(ty, bits) => {
                let size = self.types.layout(self.types.resolve(env, *ty)?)?.size;
                if size > 0 && size <= 16 { image.put(at, size, *bits); }
            }
            Constant::Aggregate(ty, variant, fields) => {
                let layout = self.types.layout(self.types.resolve(env, *ty)?)?;
                match fields {
                    Constants::Bytes(bytes) => for (i, b) in bytes.iter().enumerate() { image.put(at + layout.field(*variant, i as u64).0, 1, *b as u128); }
                    Constants::Each(all) => for (i, c) in all.iter().enumerate() { self.fill(image, at + layout.field(*variant, i as u64).0, env, c)?; }
                }
                if let Some(Some(tag)) = layout.tags.get(*variant as usize) { image.put(at + layout.tag.0, layout.tag.1, *tag as u128); }
            }
            Constant::Function(id, args) => {
                let args: Option<Vec<C>> = args.iter().map(|a| self.types.lookup(env, *a)).collect();
                let symbol = self.function(*id, args?);
                image.pointers.insert(at, symbol.to_string());
            }
            Constant::Table(index) => { let table = self.table(self.types.lookup(env, *index)?); image.pointers.insert(at, table); }
            Constant::Static(id, by) => { image.pointers.insert(at, offset(&self.static_symbol(*id), *by)); }
            Constant::Repeat(ty, count, element) => {
                let layout = self.types.layout(self.types.resolve(env, *ty)?)?;
                for i in 0..*count {
                    let at = at + layout.field(0, i).0;
                    match element { Constants::Bytes(b) => image.put(at, 1, b[0] as u128), Constants::Each(c) => self.fill(image, at, env, &c[0])? }
                }
            }
        }
        Some(())
    }

    fn define_thread_local(&self, out: &mut String, id: ItemId) {
        let found = self.types.program.locals[&id];
        let env = Self::constants_env(&found.terms);
        let layout = self.types.resolve(&env, found.ty).and_then(|c| self.types.layout(c)).expect("a thread local has a layout");
        let symbol = format!("@\"local.{:016x}\"", id.0);
        let ty = format!("thread_local global [{} x i8]", layout.size.max(1));
        self.declared.borrow_mut().insert(symbol.clone(), format!("{symbol} = external hidden {ty}, align {}", layout.align));
        writeln!(out, "{symbol} = {} {ty} zeroinitializer, align {}", self.linkage, layout.align).unwrap();
    }

    /// Where a witness's constant is: in a static, or in the witness itself.
    fn constant_of(&self, witness: C, trait_id: ItemId, index: u32) -> Option<std::result::Result<ItemId, u64>> {
        let Node::Witness(id, args) = &*self.types.node(witness) else { return None };
        let found = self.types.program.impls.get(id)?;
        if found.trait_id != trait_id { return None; }
        match found.constants.get(index as usize)? {
            ImplConstant::InStatic(id) => Some(Ok(*id)),
            ImplConstant::Forwarded(parameter, own, which) => self.constant_of(*args.get(*parameter as usize)?, *own, *which),
            ImplConstant::ConstParameter(parameter) => self.types.as_const(*args.get(*parameter as usize)?).map(Err),
        }
    }
}

include!("body.rs");
