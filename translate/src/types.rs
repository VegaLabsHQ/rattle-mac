//! Concrete types, constants and witnesses, and how types lie in memory.
//!
//! The rules are those of `logic/semantics/language/src/{Types,Layout}.antt` and `Layout/Rules.antt`,
//! in the same order and mostly with the same names.

use crate::file::{Bodies, Defined};
use crate::mir::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A type, a constant or a witness. Equal ones have equal handles.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct C(pub u32);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Node {
    /// `usize` and `isize` are `u64` and `i64` here.
    Scalar(Ty),
    Array(C, u64),
    Simd(C, u64),
    Uninit(C),
    Instance(ItemId, Rc<[C]>),
    Const(u64),
    Witness(ItemId, Rc<[C]>),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Niche { pub offset: u64, pub size: u64, pub start: u128, pub count: u128 }

#[derive(Debug)]
pub enum Parts { None, Elements(C, u64, u64), Variants(Vec<Vec<(u64, C)>>) }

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
}

impl Layout {
    fn plain(size: u64, align: u64, niche: Niche) -> Self {
        Layout { size, align, inhabited: true, niche, parts: Parts::None, tag: (0, 0), tags: Vec::new(), untagged: None }
    }
    pub fn field(&self, variant: u32, index: u64) -> (u64, C) {
        match &self.parts {
            Parts::Elements(ty, size, _) => (index * size, *ty),
            Parts::Variants(v) => v[variant as usize][index as usize],
            Parts::None => panic!("a field of a scalar"),
        }
    }
}

/// What the program's files define.
pub struct Program<'a> {
    pub functions: HashMap<ItemId, &'a Defined>,
    pub types: HashMap<ItemId, &'a TypeDefinition>,
    pub impls: HashMap<ItemId, &'a Impl>,
    pub locals: HashMap<ItemId, &'a ThreadLocal>,
    pub statics: HashMap<ItemId, &'a Static>,
    pub names: HashMap<ItemId, &'a str>,
    pub foreign: HashMap<ItemId, &'a str>,
}

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

impl ItemId {
    pub fn child(self, name: &str) -> ItemId {
        let byte = |h: u64, b: u8| (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        ItemId(byte(name.bytes().fold(self.0, byte), 0xff))
    }
    pub fn root(name: &str) -> ItemId { ItemId(FNV_OFFSET_BASIS).child(name) }
}

impl<'a> Program<'a> {
    pub fn new(crates: &'a [Bodies]) -> Self {
        let mut p = Program {
            functions: HashMap::new(), types: HashMap::new(), impls: HashMap::new(), locals: HashMap::new(),
            statics: HashMap::new(), names: HashMap::new(), foreign: HashMap::new(),
        };
        for b in crates {
            for f in &b.functions { p.names.insert(f.id, &f.name); if f.function.is_some() { p.functions.insert(f.id, f); } }
            for d in &b.declarations {
                p.names.insert(d.id, &d.name);
                match &d.declaration {
                    Declaration::Type(t) => { p.types.insert(d.id, t); }
                    Declaration::Impl(t) => { p.impls.insert(d.id, t); }
                    Declaration::ThreadLocal(t) => { p.locals.insert(d.id, t); }
                    Declaration::Static(t) => { p.statics.insert(d.id, t); }
                }
            }
            for name in &b.foreign { p.foreign.insert(ItemId::root("extern").child(name), name); }
        }
        // The headers of what one crate declares and another defines.
        for f in crates.iter().flat_map(|b| &b.linked) { p.names.entry(f.id).or_insert(&f.name); }
        p
    }
}

pub struct Types<'a> {
    pub program: &'a Program<'a>,
    nodes: RefCell<Vec<Rc<Node>>>,
    handles: RefCell<HashMap<Rc<Node>, C>>,
    layouts: RefCell<HashMap<C, Option<Rc<Layout>>>>,
    parts: RefCell<HashMap<(C, u32), Option<C>>>,
    depths: RefCell<Vec<u32>>,
}

/// The values of an item's parameters and terms. A term is evaluated when it is first used, since one
/// with no value is harmless until then.
#[derive(Clone)]
pub struct Env<'a> { terms: Vec<Option<&'a Term>>, values: RefCell<Vec<Option<Option<C>>>> }

impl<'a> Env<'a> {
    pub fn new(generics: &'a Generics, arguments: &[C]) -> Option<Self> {
        if arguments.len() != generics.parameter_count as usize { return None; }
        let mut env = Env { terms: Vec::new(), values: RefCell::default() };
        for a in arguments { env.push(*a); }
        env.extend(&generics.terms);
        Some(env)
    }
    pub fn push(&mut self, value: C) { self.terms.push(None); self.values.get_mut().push(Some(Some(value))); }
    pub fn extend(&mut self, terms: &'a [Term]) {
        for t in terms { self.terms.push(Some(t)); self.values.get_mut().push(None); }
    }
    pub fn len(&self) -> u32 { self.terms.len() as u32 }
}

/// How deeply arguments may nest, so that a function which calls itself at ever larger types ends somewhere.
pub const MAX_DEPTH: u32 = 300;

impl<'a> Types<'a> {
    pub fn new(program: &'a Program<'a>) -> Self {
        Types {
            program, nodes: RefCell::default(), handles: RefCell::default(), layouts: RefCell::default(),
            parts: RefCell::default(), depths: RefCell::default(),
        }
    }

    pub fn make(&self, node: Node) -> C {
        if let Some(c) = self.handles.borrow().get(&node) { return *c; }
        let depth = match &node {
            Node::Scalar(_) | Node::Const(_) => 0,
            Node::Array(c, _) | Node::Simd(c, _) | Node::Uninit(c) => 1 + self.depth(*c),
            Node::Instance(_, args) | Node::Witness(_, args) => 1 + args.iter().map(|a| self.depth(*a)).max().unwrap_or(0),
        };
        let node = Rc::new(node);
        let c = C(self.nodes.borrow().len() as u32);
        self.nodes.borrow_mut().push(node.clone());
        self.depths.borrow_mut().push(depth);
        self.handles.borrow_mut().insert(node, c);
        c
    }
    pub fn depth(&self, c: C) -> u32 { self.depths.borrow()[c.0 as usize] }
    pub fn node(&self, c: C) -> Rc<Node> { self.nodes.borrow()[c.0 as usize].clone() }

    pub fn scalar(&self, ty: Ty) -> C {
        self.make(Node::Scalar(match ty { Ty::Usize => Ty::Int(IntTy::U64), Ty::Isize => Ty::Int(IntTy::I64), _ => ty }))
    }

    pub fn resolve(&self, env: &Env<'a>, ty: Ty) -> Option<C> {
        match ty { Ty::Term(index) => self.lookup(env, index), _ => Some(self.scalar(ty)) }
    }

    pub fn lookup(&self, env: &Env<'a>, index: TermIndex) -> Option<C> {
        if let Some(known) = *env.values.borrow().get(index as usize)? { return known; }
        let value = self.term(env, env.terms[index as usize]?).filter(|c| self.depth(*c) <= MAX_DEPTH);
        env.values.borrow_mut()[index as usize] = Some(value);
        value
    }
    fn lookup_all(&self, env: &Env<'a>, indices: &[TermIndex]) -> Option<Vec<C>> {
        indices.iter().map(|i| self.lookup(env, *i)).collect()
    }
    fn count(&self, env: &Env<'a>, index: TermIndex) -> Option<u64> { self.as_const(self.lookup(env, index)?) }
    pub fn as_const(&self, c: C) -> Option<u64> { match *self.node(c) { Node::Const(n) => Some(n), _ => None } }

    fn term(&self, env: &Env<'a>, term: &Term) -> Option<C> {
        Some(self.make(match term {
            Term::Type(ty) => return self.resolve(env, *ty),
            Term::FixedArray(ty, n) => Node::Array(self.resolve(env, *ty)?, *n),
            Term::FixedSimd(ty, n) => Node::Simd(self.resolve(env, *ty)?, *n as u64),
            Term::MaybeUninit(ty) => Node::Uninit(self.resolve(env, *ty)?),
            Term::Named(id, args) => Node::Instance(*id, self.lookup_all(env, args)?.into()),
            Term::Const(n) => Node::Const(*n),
            Term::Array(ty, n) => Node::Array(self.lookup(env, *ty)?, self.count(env, *n)?),
            Term::Simd(ty, n) => Node::Simd(self.lookup(env, *ty)?, self.count(env, *n)?),
            Term::Impl(id, args) => Node::Witness(*id, self.lookup_all(env, args)?.into()),
            Term::Part(witness, index) => return self.part(self.lookup(env, *witness)?, *index),
            Term::Apply(witness, args) => match &*self.node(self.lookup(env, *witness)?) {
                Node::Witness(id, own) => {
                    let mut all = own.to_vec();
                    all.extend(self.lookup_all(env, args)?);
                    Node::Witness(*id, all.into())
                }
                _ => return None,
            },
        }))
    }

    pub fn impl_of(&self, witness: C) -> Option<(&'a Impl, Env<'a>)> {
        let Node::Witness(id, args) = &*self.node(witness) else { return None };
        let found: &'a Impl = self.program.impls.get(id)?;
        Some((found, Env::new(&found.generics, args)?))
    }

    /// A witness's associated type, or the witness of one of its supertraits.
    pub fn part(&self, witness: C, index: u32) -> Option<C> {
        if let Some(known) = self.parts.borrow().get(&(witness, index)) { return *known; }
        self.parts.borrow_mut().insert((witness, index), None);
        let value = self.impl_of(witness).and_then(|(i, env)| self.lookup(&env, *i.parts.get(index as usize)?));
        self.parts.borrow_mut().insert((witness, index), value);
        value
    }

    /// A witness's method, as a function and all its generic arguments.
    pub fn method(&self, witness: C, trait_id: ItemId, index: u32, more: &[C]) -> Option<(ItemId, Vec<C>)> {
        let (found, env) = self.impl_of(witness)?;
        if found.trait_id != trait_id { return None; }
        let method = found.methods.get(index as usize)?;
        let mut args = self.lookup_all(&env, &method.arguments)?;
        args.extend(more);
        Some((method.function, args))
    }

    // ---- Layouts

    pub fn layout(&self, c: C) -> Option<Rc<Layout>> {
        if let Some(known) = self.layouts.borrow().get(&c) { return known.clone(); }
        // A type that holds itself by value has no layout.
        self.layouts.borrow_mut().insert(c, None);
        let layout = self.lay_out(c).filter(|l| l.size < 1 << 47).map(Rc::new);
        self.layouts.borrow_mut().insert(c, layout.clone());
        layout
    }

    fn lay_out(&self, c: C) -> Option<Layout> {
        Some(match &*self.node(c) {
            Node::Scalar(ty) => {
                let number = |size: u64, start: u128, count: u128| Layout::plain(size, size, Niche { offset: 0, size, start, count });
                match ty {
                    Ty::Unit => Layout::plain(0, 1, Niche::default()),
                    Ty::Bool => number(1, 2, 254),
                    Ty::RawPointer => number(8, 0, 0),
                    Ty::NonNull => number(8, 0, 1),
                    Ty::Int(i) => { let size = i.width() as u64 / 8; Layout::plain(size, size, Niche::default()) }
                    Ty::Float(f) | Ty::MaybeNan(f) => { let size = f.width() as u64 / 8; Layout::plain(size, size, Niche::default()) }
                    Ty::Usize | Ty::Isize | Ty::Term(_) => return None,
                }
            }
            Node::Array(element, count) => {
                let e = self.layout(*element)?;
                let niche = if *count == 0 { Niche::default() } else { e.niche };
                Layout {
                    size: e.size.checked_mul(*count)?, align: e.align, inhabited: *count == 0 || e.inhabited, niche,
                    parts: Parts::Elements(*element, e.size, *count), tag: (0, 0), tags: Vec::new(), untagged: Some(0),
                }
            }
            Node::Simd(lane, count) => {
                let Node::Scalar(ty) = *self.node(*lane) else { return None };
                if ty == Ty::Unit || !count.is_power_of_two() { return None; }
                let e = self.layout(*lane)?;
                let size = e.size.checked_mul(*count)?;
                Layout {
                    size, align: size, inhabited: true, niche: e.niche,
                    parts: Parts::Elements(*lane, e.size, *count), tag: (0, 0), tags: Vec::new(), untagged: Some(0),
                }
            }
            Node::Uninit(inner) => { let l = self.layout(*inner)?; Layout::plain(l.size, l.align, Niche::default()) }
            Node::Instance(id, args) => {
                let definition: &'a TypeDefinition = self.program.types.get(id)?;
                let env = Env::new(&definition.generics, args)?;
                let mut variants = Vec::new();
                for fields in &definition.variants {
                    let types: Option<Vec<C>> = fields.iter().map(|t| self.resolve(&env, *t)).collect();
                    variants.push(types?);
                }
                self.arrange(definition, variants)?
            }
            Node::Const(_) | Node::Witness(..) => return None,
        })
    }

    fn arrange(&self, definition: &TypeDefinition, variants: Vec<Vec<C>>) -> Option<Layout> {
        let repr = &definition.repr;
        let mut cases = Vec::new();
        for (index, types) in variants.iter().enumerate() {
            let extents: Option<Vec<Rc<Layout>>> = types.iter().map(|t| self.layout(*t)).collect();
            let extents = extents?;
            let order: &[u32] = repr.orders.get(index).map_or(&[], |o| o);
            let offsets = place(order, 0, &extents);
            let align = extents.iter().map(|e| e.align).max().unwrap_or(0).max(1).max(repr.align);
            let size = round_up(fields_end(&offsets, &extents), align);
            let niche = best_niche(size, offsets.iter().zip(&extents).map(|(o, e)| Niche { offset: o + e.niche.offset, ..e.niche }));
            let discriminant = repr.discriminants.get(index).copied().unwrap_or(index as i64);
            cases.push(Case { index: index as u64, discriminant, order, extents, size, align, niche });
        }
        let plan = match repr.tag { Some(int) => in_front(&cases, int.width() as u64 / 8), None => best_plan(&cases) };
        let parts = cases.iter().zip(&variants).map(|(case, types)| {
            let start = plan.starts[case.index as usize];
            place(case.order, start, &case.extents).into_iter().zip(types.iter().copied()).collect()
        }).collect();
        let mut niche = plan.niche;
        if let Some((first, last)) = repr.valid {
            let count = 1u128 << (plan.size * 8);
            let past = (last as u128 + 1).min(count);
            niche = Niche { offset: 0, size: plan.size, start: past % count, count: count - (past - first as u128) };
        }
        if definition.hides_niche { niche = Niche::default(); }
        Some(Layout {
            size: plan.size, align: plan.align, inhabited: !cases.iter().all(Case::has_no_values), niche,
            parts: Parts::Variants(parts), tag: plan.tag, tags: plan.tags, untagged: plan.untagged,
        })
    }

    /// For messages and symbols.
    pub fn name(&self, c: C) -> String {
        let args = |id: &ItemId, args: &[C]| {
            let name = self.program.names.get(id).map_or_else(|| format!("{id:?}"), |n| n.to_string());
            if args.is_empty() { name } else { format!("{name}<{}>", args.iter().map(|a| self.name(*a)).collect::<Vec<_>>().join(", ")) }
        };
        match &*self.node(c) {
            Node::Scalar(Ty::Int(i)) => format!("{i:?}").to_lowercase(),
            Node::Scalar(ty) => format!("{ty:?}"),
            Node::Array(e, n) => format!("[{}; {n}]", self.name(*e)),
            Node::Simd(e, n) => format!("Simd<{}, {n}>", self.name(*e)),
            Node::Uninit(e) => format!("MaybeUninit<{}>", self.name(*e)),
            Node::Const(n) => n.to_string(),
            Node::Instance(id, a) | Node::Witness(id, a) => args(id, a),
        }
    }
}

impl IntTy {
    pub fn width(self) -> u32 {
        match self {
            IntTy::U8 | IntTy::I8 => 8, IntTy::U16 | IntTy::I16 => 16, IntTy::U32 | IntTy::I32 => 32,
            IntTy::U64 | IntTy::I64 => 64, IntTy::U128 | IntTy::I128 => 128,
        }
    }
    pub fn is_signed(self) -> bool { matches!(self, IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64 | IntTy::I128) }
}
impl Format { pub fn width(self) -> u32 { match self { Format::Binary32 => 32, Format::Binary64 => 64 } } }

struct Case<'o> { index: u64, discriminant: i64, order: &'o [u32], extents: Vec<Rc<Layout>>, size: u64, align: u64, niche: Niche }

impl Case<'_> {
    fn has_no_values(&self) -> bool { self.extents.iter().any(|e| !e.inhabited) }
    fn is_present(&self) -> bool { !(self.has_no_values() && self.extents.iter().all(|e| takes_no_room(e))) }
}

struct Plan { size: u64, align: u64, starts: Vec<u64>, tag: (u64, u64), tags: Vec<Option<u64>>, untagged: Option<u32>, niche: Niche }

fn takes_no_room(e: &Layout) -> bool { e.size == 0 && e.align == 1 }
pub fn round_up(n: u64, align: u64) -> u64 { n.div_ceil(align) * align }

fn place(order: &[u32], start: u64, extents: &[Rc<Layout>]) -> Vec<u64> {
    let mut offsets = vec![0; extents.len()];
    let mut end = start;
    for position in 0..extents.len() {
        let number = order.get(position).map_or(position, |n| *n as usize);
        offsets[number] = round_up(end, extents[number].align);
        end = offsets[number] + extents[number].size;
    }
    offsets
}
fn fields_end(offsets: &[u64], extents: &[Rc<Layout>]) -> u64 {
    offsets.iter().zip(extents).map(|(o, e)| o + e.size).max().unwrap_or(0)
}

/// The largest niche. Of equals it is the first in memory, unless the last has more room before it than
/// the first has after it.
fn best_niche(size: u64, niches: impl Iterator<Item = Niche>) -> Niche {
    let (mut first, mut last) = (Niche::default(), Niche::default());
    for gap in niches {
        if gap.count > first.count { (first, last) = (gap, gap); continue; }
        if gap.count < first.count || gap.count == 0 { continue; }
        // Equal offsets go to the later one, as `last_best` does.
        if gap.offset <= first.offset { first = gap; }
        if gap.offset >= last.offset { last = gap; }
    }
    if first.offset > 0 && size - (first.offset + first.size) < last.offset { last } else { first }
}

fn best_plan(cases: &[Case]) -> Plan {
    if cases.iter().filter(|c| c.is_present()).count() <= 1 { return with_no_tag(cases); }
    let plain = in_front(cases, tag_size(cases));
    match in_niche(cases) {
        Some(other) if other.size < plain.size || other.size == plain.size && plain.niche.count < other.niche.count => other,
        _ => plain,
    }
}

fn cases_align(cases: &[Case]) -> u64 { cases.iter().map(|c| c.align).max().unwrap_or(0).max(1) }

fn with_no_tag(cases: &[Case]) -> Plan {
    let only = cases.iter().find(|c| c.is_present());
    let align = cases_align(cases);
    Plan {
        size: round_up(cases.iter().map(|c| c.size).max().unwrap_or(0), align), align, starts: vec![0; cases.len()],
        tag: (0, 0), tags: vec![None; cases.len()], untagged: only.map(|c| c.index as u32), niche: only.map_or(Niche::default(), |c| c.niche),
    }
}

fn tag_size(cases: &[Case]) -> u64 {
    let first_align = |c: &Case| {
        let mut positions = (0..c.extents.len()).map(|p| c.order.get(p).map_or(p, |n| *n as usize));
        positions.find(|n| !takes_no_room(&c.extents[*n])).map_or(32, |n| c.extents[n].align)
    };
    let room = cases.iter().map(first_align).min().unwrap_or(32).min(32);
    let used = || cases.iter().filter(|c| !c.has_no_values()).map(|c| c.discriminant as i128);
    let below = used().map(|d| -d).max().unwrap_or(0).max(0);
    let above = used().max().unwrap_or(0).max(0);
    let fits = |size: u64| { let limit = 1i128 << (size * 8 - (below != 0) as u64); below <= limit && above < limit };
    let narrowest = [1, 2, 4].into_iter().find(|s| fits(*s)).unwrap_or(8);
    if room <= 16 { narrowest.max(room.min(8)) } else { narrowest }
}

fn in_front(cases: &[Case], size: u64) -> Plan {
    let align = size.max(cases_align(cases));
    let count = 1u128 << (size * 8);
    let number = |c: &Case| (c.discriminant as i128).rem_euclid(count as i128) as u64;
    let last = cases.iter().map(|c| fields_end(&place(c.order, size, &c.extents), &c.extents)).max().unwrap_or(0);
    let used: Vec<u64> = cases.iter().filter(|c| !c.has_no_values()).map(number).collect();
    let (start, free) = longest_gap(count, &used);
    Plan {
        size: round_up(size.max(last), align), align, starts: vec![size; cases.len()], tag: (0, size),
        tags: cases.iter().map(|c| (!c.has_no_values()).then(|| number(c))).collect(), untagged: None,
        niche: Niche { offset: 0, size, start, count: free },
    }
}

fn longest_gap(count: u128, used: &[u64]) -> (u128, u128) {
    let Some(greatest) = used.iter().copied().max() else { return (1, count - 1) };
    let mut sorted = used.to_vec();
    sorted.sort_unstable();
    let mut best: Option<((u128, u128), u64)> = None;
    for n in used {
        let at = sorted.binary_search(n).unwrap();
        let next = sorted[(at + 1) % sorted.len()] as u128;
        let free = (next + count - *n as u128 - 1) % count;
        let score = (free, (greatest as u128 + count - *n as u128 - 1) % count);
        // Of equal scores the last wins.
        if best.is_none_or(|(b, _)| score >= b) { best = Some((score, *n)); }
    }
    let ((free, _), n) = best.unwrap();
    ((n as u128 + 1) % count, free)
}

fn takes_the_end(gap: &Niche, wanted: u128) -> bool {
    let count = 1u128 << (gap.size * 8);
    let end = gap.start + gap.count;
    let (first_valid, last_valid) = (end % count, (gap.start + count - 1) % count);
    let from_zero = |n: u128| (n % count).min(count - n % count);
    if wanted == 1 && !(first_valid == 0 && last_valid == 1) { return from_zero(end - 1) <= from_zero(gap.start); }
    first_valid <= last_valid && if first_valid + last_valid < count { wanted <= first_valid } else { count < last_valid + wanted }
}

fn in_niche(cases: &[Case]) -> Option<Plan> {
    let most = cases.iter().map(|c| c.size).max()?;
    let host = cases.iter().rev().find(|c| c.size == most)?;
    let gap = host.niche;
    let guests = || cases.iter().filter(|c| c.is_present() && c.index != host.index).map(|c| c.index);
    let lowest = guests().min().unwrap_or(cases.len() as u64);
    let wanted = (guests().max().unwrap_or(0) + 1).saturating_sub(lowest) as u128;
    if wanted > gap.count { return None; }
    let left = gap.count - wanted;
    let at_end = takes_the_end(&gap, wanted);
    let first_tag = gap.start + if at_end { left } else { 0 };
    let align = cases_align(cases);
    let size = round_up(host.size, align);
    let start = |c: &Case| if c.index == host.index || c.size <= gap.offset { 0 } else { round_up(gap.offset + gap.size, c.align) };
    if !cases.iter().all(|c| start(c) + c.size <= size) { return None; }
    let tag_of = |c: &Case| {
        let is_guest = c.index >= lowest && ((c.index - lowest) as u128) < wanted && c.index != host.index;
        is_guest.then(|| ((first_tag + (c.index - lowest) as u128) % (1u128 << (gap.size * 8))) as u64)
    };
    Some(Plan {
        size, align, starts: cases.iter().map(start).collect(), tag: (gap.offset, gap.size), tags: cases.iter().map(tag_of).collect(),
        untagged: Some(host.index as u32),
        niche: Niche { start: gap.start + if at_end { 0 } else { wanted }, count: left, ..gap },
    })
}
