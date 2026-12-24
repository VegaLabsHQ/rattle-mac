// The bodies of functions. `emit.rs` includes this.

enum Scope { Block(String, Cell<bool>), Loop(String), Storage(String, u64) }

struct Held { c: C, kind: Kind, at: String }

pub struct Fun<'u, 'a> {
    pub unit: &'u Unit<'a>,
    env: Env<'a>,
    allocas: String,
    out: String,
    count: usize,
    held: Vec<Held>,
    scopes: Vec<Scope>,
    /// Nothing reaches what comes next.
    dead: bool,
    is_coroutine: bool,
    result: Pass,
    name: &'a str,
    /// It depends on which tables the program has.
    is_opener: bool,
}

fn assigned(body: &Body, out: &mut HashSet<Local>) {
    for s in body {
        match s {
            Statement::Assign(l, _) | Statement::Vector(l, _) | Statement::Bulk(l, ..) | Statement::Call(l, ..) | Statement::ReadConstant(l, ..) => { out.insert(*l); }
            Statement::WithStorage(l, _, b) => { out.insert(*l); assigned(b, out) }
            Statement::WithWitness(.., b) | Statement::Block(b) | Statement::Loop(b) => assigned(b, out),
            Statement::Cond(_, a, b) => { assigned(a, out); assigned(b, out) }
            Statement::Switch(_, arms, b) => { for a in arms { assigned(&a.body, out) } assigned(b, out) }
            _ => {}
        }
    }
}

impl<'a> Unit<'a> {
    fn define(&self, out: &mut String, id: ItemId, args: Vec<C>) {
        let symbol = self.instances.borrow()[&(id, args.clone())].clone();
        let found: &'a Defined = self.types.program.functions[&id];
        let function = found.function.as_ref().unwrap();
        let mut flags = String::from("nounwind \"frame-pointer\"=\"non-leaf\" \"target-cpu\"=\"apple-m1\"");
        if found.insistent { flags += " alwaysinline" } else if found.inline { flags += " inlinehint" }
        if found.cold { flags += " cold" }
        let table_count = self.table_list.borrow().len();
        let mut is_opener = false;
        let body = Env::new(&function.generics, &args).and_then(|env| {
            let mut fun = Fun {
                unit: self, env, allocas: String::new(), out: String::new(), count: 0, held: Vec::new(), scopes: Vec::new(), dead: false,
                is_coroutine: !matches!(function.entry, Entry::Start), result: Pass::Empty, name: &found.name, is_opener: false,
            };
            let made = fun.function(function);
            is_opener = fun.is_opener;
            made
        });
        match body {
            Some((result, parameters, text)) => {
                let types: Vec<&str> = parameters.split(", ").map(|p| p.rsplit_once(' ').map_or(p, |p| p.0)).collect();
                self.declared.borrow_mut().insert(symbol.to_string(), format!("declare hidden {result} {symbol}({}) nounwind", types.join(", ")));
                let text = format!("define {} {result} {symbol}({parameters}) {flags} {{\n{text}}}\n\n", self.linkage);
                if is_opener { self.openers.borrow_mut().insert((id, args), (table_count, text)); } else { out.push_str(&text); }
            }
            None => {
                // Calling a function whose types have no layout aborts.
                self.problem(format!("no layout or term in {}", found.name));
                let result = Env::new(&function.generics, &args).and_then(|env| self.types.resolve(&env, function.result)).and_then(|c| self.pass(c));
                let result = result.map_or("void".into(), |p| Self::result_type(&p));
                self.declared.borrow_mut().insert(symbol.to_string(), format!("declare hidden {result} {symbol}()"));
                write!(out, "define {} {result} {symbol}() {{\n  call void @rattle_abort(i32 3)\n  unreachable\n}}\n\n", self.linkage).unwrap();
            }
        }
    }
}

use crate::file::Defined;

impl<'u, 'a> Fun<'u, 'a> {
    fn function(&mut self, f: &'a Function) -> Option<(String, String, String)> {
        for index in 0..self.env.len() { self.unit.types.lookup(&self.env, index)?; }
        let result = self.unit.types.resolve(&self.env, f.result)?;
        self.result = self.unit.pass(result)?;
        let mut parameters = Vec::new();
        if let Pass::Pointer = self.result { parameters.push("ptr noalias %ret".to_string()); }
        let mut changed = HashSet::new();
        assigned(&f.body, &mut changed);
        for (index, ty) in f.parameters.iter().chain(&f.variables).enumerate() {
            let c = self.unit.types.resolve(&self.env, *ty)?;
            let (kind, layout) = (self.unit.kind(c)?, self.unit.types.layout(c)?);
            let mut at = format!("%l{index}");
            let is_parameter = index < f.parameters.len();
            let pass = if is_parameter { self.unit.pass(c)? } else { Pass::Empty };
            let borrowed = matches!(pass, Pass::Pointer) && !changed.contains(&(index as u32));
            if borrowed { at = format!("%a{index}"); }
            else if kind != Kind::Empty { writeln!(self.allocas, "  {at} = alloca [{} x i8], align {}", layout.size, layout.align.max(8)).unwrap(); }
            match &pass {
                Pass::Empty => {}
                Pass::Pointer => {
                    parameters.push(format!("ptr noalias nocapture readonly %a{index}"));
                    if !borrowed { self.copy(&at, &format!("%a{index}"), layout.size); }
                }
                Pass::Leaves(leaves) => for (i, (by, ty)) in leaves.iter().enumerate() {
                    parameters.push(format!("{ty} %a{index}.{i}"));
                    let to = self.moved(&at, *by);
                    writeln!(self.out, "  store {ty} %a{index}.{i}, ptr {to}, align 1").unwrap();
                },
                Pass::Words(n) => {
                    let ty = if *n == 1 { "i64".to_string() } else { format!("[{n} x i64]") };
                    parameters.push(format!("{ty} %a{index}"));
                    let words = self.scratch(n * 8, 8);
                    writeln!(self.out, "  store {ty} %a{index}, ptr {words}").unwrap();
                    self.copy(&at, &words, layout.size);
                }
            }
            self.held.push(Held { c, kind, at });
        }
        if let Entry::Resume(place, local, count) = &f.entry {
            let (from, _, _) = self.place(place)?;
            let tag = self.ins(format!("load i32, ptr {from}, align 4"));
            let c = self.unit.types.scalar(U32);
            self.set(*local, Val { c, v: V::Value(tag.clone()) })?;
            let lost = self.new_label();
            let list: String = (0..*count).map(|n| format!(" i32 {n}, label %resume{n}")).collect();
            writeln!(self.out, "  switch i32 {tag}, label %{lost} [{list} ]").unwrap();
            self.begin(&lost);
            self.abort(0);
        }
        self.body(&f.body);
        if !self.dead { self.out.push_str("  unreachable\n"); }
        let text = format!("{}{}", self.allocas, self.out);
        Some((Unit::result_type(&self.result), parameters.join(", "), text))
    }

    // ---- Writing instructions

    pub fn ins(&mut self, text: String) -> String {
        self.count += 1;
        writeln!(self.out, "  %t{} = {text}", self.count).unwrap();
        format!("%t{}", self.count)
    }
    pub fn intrinsic(&mut self, name: &str, result: &str, arguments: &str) -> String {
        self.declare(name, result, arguments);
        self.ins(format!("call {result} @{name}({arguments})"))
    }
    fn perform(&mut self, name: &str, arguments: &str) {
        self.declare(name, "void", arguments);
        writeln!(self.out, "  call void @{name}({arguments})").unwrap();
    }
    fn declare(&mut self, name: &str, result: &str, arguments: &str) {
        // Commas within a type's brackets don't occur in arguments here.
        let types: Vec<String> = arguments.split(", ").filter(|a| !a.is_empty()).map(|a| {
            let a = a.trim();
            if let Some(stripped) = a.strip_prefix('<') { format!("<{}>", stripped.split('>').next().unwrap()) } else { a.split(' ').next().unwrap().to_string() }
        }).collect();
        let immediate = if name.contains("fix.sat") { " immarg" } else { "" };
        let mut list = types.join(", ");
        list.push_str(immediate);
        if ["ctlz", "cttz", "llvm.abs", "memcpy", "memmove", "memset"].iter().any(|n| name.contains(n)) { list.push_str(" immarg"); }
        if name.contains("lifetime") { list = "i64 immarg, ptr nocapture".into(); }
        self.unit.intrinsics.borrow_mut().insert(format!("declare {result} @{name}({list})"));
    }
    pub fn unsupported(&mut self, what: String) -> String {
        self.unit.problem(format!("unsupported: {what}"));
        "poison".into()
    }

    fn new_label(&mut self) -> String { self.count += 1; format!("b{}", self.count) }
    fn begin(&mut self, label: &str) { writeln!(self.out, "{label}:").unwrap(); self.dead = false; }
    fn jump(&mut self, label: &str) {
        if !self.dead { writeln!(self.out, "  br label %{label}").unwrap(); }
        self.dead = true;
    }
    fn abort(&mut self, kind: u32) {
        writeln!(self.out, "  call void @rattle_abort(i32 {kind})\n  unreachable").unwrap();
        self.dead = true;
    }

    fn scratch(&mut self, size: u64, align: u64) -> String {
        self.count += 1;
        writeln!(self.allocas, "  %s{} = alloca [{size} x i8], align {align}", self.count).unwrap();
        format!("%s{}", self.count)
    }
    fn moved(&mut self, at: &str, by: u64) -> String {
        if by == 0 { at.into() } else { self.ins(format!("getelementptr i8, ptr {at}, i64 {by}")) }
    }
    fn copy(&mut self, to: &str, from: &str, size: u64) {
        if size > 0 && to != from { self.perform("llvm.memcpy.p0.p0.i64", &format!("ptr {to}, ptr {from}, i64 {size}, i1 false")); }
    }

    // ---- Values

    fn concrete(&self, ty: Ty) -> Option<C> { self.unit.types.resolve(&self.env, ty) }
    fn size(&self, c: C) -> Option<u64> { Some(self.unit.types.layout(c)?.size) }

    pub fn read(&mut self, operand: &Operand) -> Option<Val> {
        let (ty, bits) = match operand {
            Operand::Copy(l) => {
                let held = &self.held[*l as usize];
                let (c, at) = (held.c, held.at.clone());
                let v = match held.kind {
                    Kind::Empty => V::Empty,
                    Kind::Value(t) => V::Value(self.ins(format!("load {}, ptr {at}, align 1", t.ll()))),
                    Kind::Bytes => V::Bytes(at),
                };
                return Some(Val { c, v });
            }
            Operand::Constant(ty, bits) => (*ty, *bits as u128),
            Operand::WideConstant(ty, bits) => (*ty, *bits),
        };
        let c = self.concrete(ty)?;
        let v = match self.unit.kind(c)? {
            Kind::Empty => V::Empty,
            Kind::Value(t) => V::Value(constant(t.s, bits)),
            // Only a `MaybeUninit` has constants, which are uninitialized.
            Kind::Bytes => { let layout = self.unit.types.layout(c)?; V::Bytes(self.scratch(layout.size, layout.align)) }
        };
        Some(Val { c, v })
    }

    /// An SSA value, for a scalar or a vector.
    fn value(&mut self, operand: &Operand) -> Option<(String, T)> {
        let val = self.read(operand)?;
        match (val.v, self.unit.kind(val.c)?) { (V::Value(s), Kind::Value(t)) => Some((s, t)), _ => { self.unsupported(format!("a scalar was wanted in {}", self.name)); None } }
    }

    /// Reads a value of this type from memory.
    fn load(&mut self, at: &str, c: C, align: u64) -> Option<Val> {
        let v = match self.unit.kind(c)? {
            Kind::Empty => V::Empty,
            Kind::Value(t) => V::Value(self.ins(format!("load {}, ptr {at}, align {align}", t.ll()))),
            Kind::Bytes => V::Bytes(at.into()),
        };
        Some(Val { c, v })
    }
    fn store(&mut self, at: &str, val: &Val, align: u64) -> Option<()> {
        match (&val.v, self.unit.kind(val.c)?) {
            (V::Value(s), Kind::Value(t)) => writeln!(self.out, "  store {} {s}, ptr {at}, align {align}", t.ll()).unwrap(),
            (V::Bytes(from), _) => { let size = self.size(val.c)?; self.copy(at, from, size) }
            _ => {}
        }
        Some(())
    }
    fn set(&mut self, local: Local, val: Val) -> Option<()> {
        let at = self.held[local as usize].at.clone();
        if let V::Bytes(from) = &val.v {
            if *from == at { return Some(()); }
            // A part of a local may move to its start.
            let size = self.size(val.c)?;
            self.perform("llvm.memmove.p0.p0.i64", &format!("ptr {at}, ptr {from}, i64 {size}, i1 false"));
            return Some(());
        }
        self.store(&at, &val, 1)
    }
    fn set_value(&mut self, local: Local, s: String) -> Option<()> { let c = self.held[local as usize].c; self.set(local, Val { c, v: V::Value(s) }) }

    /// In memory, for a field or another type to be read from.
    fn in_memory(&mut self, val: &Val) -> Option<String> {
        if let V::Bytes(at) = &val.v { return Some(at.clone()); }
        let layout = self.unit.types.layout(val.c)?;
        let at = self.scratch(layout.size.max(1), layout.align);
        self.store(&at, val, 1)?;
        Some(at)
    }

    // ---- Places

    /// A place's address and type, and whether it is aligned as its type asks.
    fn place(&mut self, place: &Place) -> Option<(String, C, bool)> {
        let (mut at, _) = self.value(&place.pointer)?;
        let (mut c, mut by, mut aligned) = (self.concrete(place.ty)?, 0u64, true);
        for p in &place.projections {
            let (index, step) = match p {
                Projection::Unaligned => { aligned = false; continue }
                Projection::Field(variant, index) => { let (o, ty) = self.unit.types.layout(c)?.field(*variant, *index as u64); by += o; c = ty; continue }
                Projection::Element(index) => { let (step, ty) = { let l = self.unit.types.layout(c)?; let Parts::Elements(ty, step, _) = l.parts else { return None }; (step, ty) }; c = ty; (index, step) }
                Projection::Further(index) => (index, self.size(c)?),
            };
            if let Operand::Constant(_, n) = index { by = by.wrapping_add(n.wrapping_mul(step)); continue; }
            let (index, _) = self.value(index)?;
            let base = self.moved(&at, by);
            by = 0;
            at = self.ins(if step == 1 { format!("getelementptr i8, ptr {base}, i64 {index}") } else { format!("getelementptr [{step} x i8], ptr {base}, i64 {index}") });
        }
        Some((self.moved(&at, by), c, aligned))
    }
    fn align_at(&self, c: C, aligned: bool) -> Option<u64> { Some(if aligned { self.unit.types.layout(c)?.align } else { 1 }) }

    /// The number of the variant whose tag this is, as an `i32`.
    fn variant(&mut self, layout: &Layout, at: &str, aligned: bool) -> String {
        let (by, size) = layout.tag;
        if size == 0 { return layout.untagged.unwrap_or(0).to_string(); }
        let from = self.moved(at, by);
        let align = if aligned { size.min(layout.align) } else { 1 };
        let bits = size * 8;
        let tag = self.ins(format!("load i{bits}, ptr {from}, align {align}"));
        let mask = u64::MAX >> (64 - bits);
        let known: Vec<(u64, u64)> = layout.tags.iter().enumerate().filter_map(|(v, t)| t.map(|t| (v as u64, t))).collect();
        let Some((first, tag0)) = known.first().copied() else { return layout.untagged.unwrap_or(0).to_string() };
        let delta = tag0.wrapping_sub(first) & mask;
        if known.iter().all(|(v, t)| t.wrapping_sub(*v) & mask == delta) {
            let moved = if delta == 0 { tag.clone() } else { self.ins(format!("sub i{bits} {tag}, {delta}")) };
            let narrow = match bits { 32 => moved.clone(), 64 => self.ins(format!("trunc i64 {moved} to i32")), _ => self.ins(format!("zext i{bits} {moved} to i32")) };
            let Some(host) = layout.untagged else { return narrow };
            let last = known.last().unwrap().0;
            let from_first = if first == 0 { moved } else { self.ins(format!("sub i{bits} {moved}, {first}")) };
            let is_guest = self.ins(format!("icmp ule i{bits} {from_first}, {}", last - first));
            return self.ins(format!("select i1 {is_guest}, i32 {narrow}, i32 {host}"));
        }
        let mut found = layout.untagged.map_or(first.to_string(), |h| h.to_string());
        for (v, t) in known {
            let same = self.ins(format!("icmp eq i{bits} {tag}, {t}"));
            found = self.ins(format!("select i1 {same}, i32 {v}, i32 {found}"));
        }
        found
    }

    // ---- Witnesses

    /// A witness that is known here, or a table's address.
    fn witness(&mut self, source: &GenericArg) -> Option<std::result::Result<C, String>> {
        Some(match source {
            GenericArg::Known(index) => Ok(self.unit.types.lookup(&self.env, *index)?),
            GenericArg::FromTable(table) => Err(self.value(table)?.0),
            GenericArg::TablePart(table, index) => {
                let table = self.value(table)?.0;
                self.unit.used_parts.borrow_mut().insert(*index);
                let entry = self.ins(format!("getelementptr i8, ptr {table}, i64 -{}", (*index as u64 + 1) * 8));
                Err(self.ins(format!("load ptr, ptr {entry}, align 8, !invariant.load !{{}}")))
            }
        })
    }
    fn witness_address(&mut self, source: &GenericArg) -> Option<String> {
        Some(match self.witness(source)? { Ok(c) => self.unit.table(c), Err(at) => at })
    }
    fn arguments(&self, args: &[GenericArg]) -> Option<Vec<C>> {
        args.iter().map(|a| match a { GenericArg::Known(i) => self.unit.types.lookup(&self.env, *i), _ => None }).collect()
    }

    fn callee(&mut self, f: &FunctionRef) -> Option<String> {
        Some(match f {
            FunctionRef::Function(id, args) => { let args = self.arguments(args)?; self.unit.function(*id, args).to_string() }
            FunctionRef::Method(source, trait_id, index, more) => match self.witness(source)? {
                Ok(witness) => {
                    let more = self.arguments(more)?;
                    let Some((id, args)) = self.unit.types.method(witness, *trait_id, *index, &more) else {
                        self.unit.problem(format!("no method {index} in {}", self.unit.types.name(witness)));
                        return None;
                    };
                    self.unit.function(id, args).to_string()
                }
                Err(table) if !more.is_empty() => {
                    let more = self.arguments(more)?;
                    let home = self.scratch(8, 8);
                    self.among_tables(&table, *trait_id, |me, witness| match me.unit.types.method(witness, *trait_id, *index, &more) {
                        Some((id, args)) => { let f = me.unit.function(id, args); writeln!(me.out, "  store ptr {f}, ptr {home}").unwrap() }
                        None => me.abort(3),
                    });
                    self.ins(format!("load ptr, ptr {home}"))
                }
                Err(table) => {
                    self.unit.used_methods.borrow_mut().insert((*trait_id, *index));
                    let entry = self.moved(&table, *index as u64 * 8);
                    self.ins(format!("load ptr, ptr {entry}, align 8, !invariant.load !{{}}"))
                }
            },
            FunctionRef::Indirect(p) => self.value(p)?.0,
            FunctionRef::IndirectC(p) => { self.unit.problem("a call through a C pointer".into()); self.value(p)?.0 }
        })
    }

    fn call(&mut self, target: Local, f: &FunctionRef, operands: &[Operand]) -> Option<()> {
        let callee = self.callee(f)?;
        let (result, home) = { let h = &self.held[target as usize]; (h.c, h.at.clone()) };
        let pass = self.unit.pass(result)?;
        let layout = self.unit.types.layout(result)?;
        let mut arguments = Vec::new();
        let mut returned = home.clone();
        if let Pass::Pointer = pass {
            if operands.iter().any(|o| *o == Operand::Copy(target)) { returned = self.scratch(layout.size, layout.align); }
            arguments.push(format!("ptr noalias {returned}"));
        }
        for operand in operands {
            let val = self.read(operand)?;
            match self.unit.pass(val.c)? {
                Pass::Empty => {}
                Pass::Pointer => { let at = self.in_memory(&val)?; arguments.push(format!("ptr noalias nocapture readonly {at}")); }
                Pass::Leaves(leaves) => {
                    if let V::Value(s) = &val.v { arguments.push(format!("{} {s}", leaves[0].1)); continue; }
                    let V::Bytes(at) = &val.v else { return None };
                    for (by, ty) in leaves.iter() {
                        let from = self.moved(at, *by);
                        let part = self.ins(format!("load {ty}, ptr {from}, align 1"));
                        arguments.push(format!("{ty} {part}"));
                    }
                }
                Pass::Words(n) => { let (ty, s) = self.words(&val, n)?; arguments.push(format!("{ty} {s}")); }
            }
        }
        let ty = Unit::result_type(&pass);
        if callee.starts_with("@rattle_shim_") {
            // C has a `bool` fill its register. Other types that cross are passed as ours are.
            for a in &mut arguments { if let Some(value) = a.strip_prefix("i8 ") { *a = format!("i8 zeroext {value}"); } }
            let types: Vec<&str> = arguments.iter().map(|a| a.rsplit_once(' ').unwrap().0).collect();
            self.unit.declared.borrow_mut().insert(callee.clone(), format!("declare {ty} {callee}({})", types.join(", ")));
        }
        let call = format!("call {ty} {callee}({})", arguments.join(", "));
        match &pass {
            Pass::Empty | Pass::Pointer => writeln!(self.out, "  {call}").unwrap(),
            Pass::Words(n) => {
                let r = self.ins(call);
                let words = self.scratch(n * 8, 8);
                writeln!(self.out, "  store {ty} {r}, ptr {words}").unwrap();
                self.copy(&home, &words, layout.size);
            }
            Pass::Leaves(leaves) => {
                let r = self.ins(call);
                for (i, (by, leaf)) in leaves.iter().enumerate() {
                    let part = if leaves.len() == 1 { r.clone() } else { self.ins(format!("extractvalue {ty} {r}, {i}")) };
                    let to = self.moved(&home, *by);
                    writeln!(self.out, "  store {leaf} {part}, ptr {to}, align 1").unwrap();
                }
            }
        }
        if returned != home { self.copy(&home, &returned, layout.size); }
        if !layout.inhabited { self.out.push_str("  unreachable\n"); self.dead = true; }
        Some(())
    }

    fn words(&mut self, val: &Val, n: u64) -> Option<(String, String)> {
        let at = self.in_memory(val)?;
        let words = self.scratch(n * 8, 8);
        let size = self.size(val.c)?;
        self.copy(&words, &at, size);
        let ty = if n == 1 { "i64".to_string() } else { format!("[{n} x i64]") };
        let s = self.ins(format!("load {ty}, ptr {words}"));
        Some((ty, s))
    }

    fn finish(&mut self, operand: &Operand) -> Option<()> {
        let val = self.read(operand)?;
        let pass = self.result.clone();
        let ty = Unit::result_type(&pass);
        match &pass {
            Pass::Empty => self.out.push_str("  ret void\n"),
            Pass::Pointer => { self.store("%ret", &val, 1)?; self.out.push_str("  ret void\n") }
            Pass::Words(n) => { let (ty, s) = self.words(&val, *n)?; writeln!(self.out, "  ret {ty} {s}").unwrap() }
            Pass::Leaves(leaves) => {
                let at = match &val.v { V::Value(s) => { writeln!(self.out, "  ret {ty} {s}").unwrap(); self.dead = true; return Some(()) } V::Bytes(at) => at.clone(), V::Empty => return None };
                let mut all = String::from("poison");
                for (i, (by, leaf)) in leaves.iter().enumerate() {
                    let from = self.moved(&at, *by);
                    let part = self.ins(format!("load {leaf}, ptr {from}, align 1"));
                    all = if leaves.len() == 1 { part } else { self.ins(format!("insertvalue {ty} {all}, {leaf} {part}, {i}")) };
                }
                writeln!(self.out, "  ret {ty} {all}").unwrap()
            }
        }
        self.dead = true;
        Some(())
    }

    /// Does something for whichever of a trait's tables this is. The whole program is known, so it is one of them.
    fn among_tables(&mut self, table: &str, trait_id: ItemId, mut each: impl FnMut(&mut Self, C)) {
        self.is_opener = true;
        let end = self.new_label();
        let mut goes_on = false;
        for witness in self.unit.tables_of(trait_id) {
            let (own, next) = (self.new_label(), self.new_label());
            let address = self.unit.table(witness);
            let is_same = self.ins(format!("icmp eq ptr {table}, {address}"));
            writeln!(self.out, "  br i1 {is_same}, label %{own}, label %{next}").unwrap();
            self.begin(&own);
            each(self, witness);
            goes_on |= !self.dead;
            self.jump(&end);
            self.begin(&next);
        }
        self.out.push_str("  unreachable\n");
        self.dead = true;
        if goes_on { self.begin(&end); }
    }

    // ---- Statements

    fn body(&mut self, body: &'a Body) {
        for s in body {
            if self.dead {
                // A coroutine may come back to a label in here.
                if !self.is_coroutine { return; }
                let label = self.new_label();
                self.begin(&label);
            }
            if self.statement(s).is_none() {
                self.unit.problem(format!("a statement with no layout in {}", self.name));
                if !self.dead { self.abort(3); }
            }
        }
    }

    fn statement(&mut self, s: &'a Statement) -> Option<()> {
        match s {
            Statement::Assign(target, rvalue) => { let val = self.rvalue(*target, rvalue)?; self.set(*target, val)? }
            Statement::Store(place, source) => {
                let (at, c, aligned) = self.place(place)?;
                let align = self.align_at(c, aligned)?;
                let val = self.read(source)?;
                self.store(&at, &val, align)?
            }
            Statement::Vector(target, op) => self.vector(*target, op)?,
            Statement::Bulk(target, op, sources) => {
                let (to, _) = self.value(&sources[0])?;
                let (from, _) = self.value(&sources[1])?;
                let (size, _) = self.value(&sources[2])?;
                match op {
                    BulkOp::CopyBytes => self.perform("llvm.memmove.p0.p0.i64", &format!("ptr {to}, ptr {from}, i64 {size}, i1 false")),
                    BulkOp::CopyNonoverlapping => self.perform("llvm.memcpy.p0.p0.i64", &format!("ptr {to}, ptr {from}, i64 {size}, i1 false")),
                    BulkOp::FillBytes => self.perform("llvm.memset.p0.i64", &format!("ptr {to}, i8 {from}, i64 {size}, i1 false")),
                    BulkOp::CompareBytes => {
                        let r = self.intrinsic("memcmp", "i32", &format!("ptr {to}, ptr {from}, i64 {size}"));
                        let (more, less) = (self.ins(format!("icmp sgt i32 {r}, 0")), self.ins(format!("icmp slt i32 {r}, 0")));
                        let (more, less) = (self.ins(format!("zext i1 {more} to i8")), self.ins(format!("zext i1 {less} to i8")));
                        let r = self.ins(format!("sub i8 {more}, {less}"));
                        self.set_value(*target, r)?
                    }
                }
            }
            Statement::Call(target, f, operands) => self.call(*target, f, operands)?,
            Statement::ReadConstant(target, source, trait_id, index) => {
                let Ok(witness) = self.witness(source)? else { self.unsupported("a constant of a dyn".into()); return None };
                let c = self.held[*target as usize].c;
                let val = match self.unit.constant_of(witness, *trait_id, *index)? {
                    Ok(id) => { let at = self.unit.static_symbol(id); let align = self.align_at(c, true)?; self.load(&at, c, align)? }
                    Err(n) => Val { c, v: V::Value(n.to_string()) },
                };
                self.set(*target, val)?
            }
            Statement::WithStorage(target, ty, body) => {
                let layout = { let c = self.concrete(*ty)?; self.unit.types.layout(c)? };
                let at = self.scratch(layout.size.max(1), layout.align);
                let size = layout.size.max(1);
                if !self.is_coroutine { self.perform("llvm.lifetime.start.p0", &format!("i64 {size}, ptr {at}")); }
                self.set_value(*target, at.clone())?;
                self.scopes.push(Scope::Storage(at.clone(), size));
                self.body(body);
                self.scopes.pop();
                if !self.dead && !self.is_coroutine { self.perform("llvm.lifetime.end.p0", &format!("i64 {size}, ptr {at}")); }
            }
            Statement::WithWitness(table, trait_id, terms, variables, body) => {
                let (table, _) = self.value(table)?;
                let (outer, outer_count) = (self.env.clone(), self.held.len());
                self.among_tables(&table, *trait_id, |me, witness| {
                    me.env.push(witness);
                    me.env.extend(terms);
                    let mut open = || -> Option<()> {
                        for index in outer.len()..me.env.len() { me.unit.types.lookup(&me.env, index)?; }
                        for ty in variables {
                            let c = me.concrete(*ty)?;
                            let (kind, layout) = (me.unit.kind(c)?, me.unit.types.layout(c)?);
                            let at = me.scratch(layout.size.max(1), layout.align.max(8));
                            me.held.push(Held { c, kind, at });
                        }
                        Some(())
                    };
                    if open().is_some() { me.body(body) } else { me.abort(3) }
                    me.env = outer.clone();
                    me.held.truncate(outer_count);
                });
            }
            Statement::Cond(test, on_true, on_false) => {
                let (test, _) = self.value(test)?;
                let test = self.ins(format!("trunc i8 {test} to i1"));
                let (a, b, end) = (self.new_label(), self.new_label(), self.new_label());
                writeln!(self.out, "  br i1 {test}, label %{a}, label %{b}").unwrap();
                let mut goes_on = false;
                for (label, body) in [(a, on_true), (b, on_false)] {
                    self.begin(&label);
                    self.body(body);
                    goes_on |= !self.dead;
                    self.jump(&end);
                }
                if goes_on { self.begin(&end); }
            }
            Statement::Switch(test, arms, otherwise) => {
                let (test, t) = self.value(test)?;
                let (last, end) = (self.new_label(), self.new_label());
                let labels: Vec<String> = arms.iter().map(|_| self.new_label()).collect();
                let ty = t.ll();
                let mut list = String::new();
                let mut seen = HashSet::new();
                for (arm, label) in arms.iter().zip(&labels) {
                    for key in &arm.keys { if seen.insert(*key) { write!(list, " {ty} {key}, label %{label}").unwrap(); } }
                }
                writeln!(self.out, "  switch {ty} {test}, label %{last} [{list} ]").unwrap();
                let mut goes_on = false;
                for (label, body) in labels.iter().zip(arms.iter().map(|a| &a.body)).chain([(&last, otherwise)]) {
                    self.begin(label);
                    self.body(body);
                    goes_on |= !self.dead;
                    self.jump(&end);
                }
                if goes_on { self.begin(&end); }
            }
            Statement::Block(body) => {
                let end = self.new_label();
                self.scopes.push(Scope::Block(end.clone(), Cell::new(false)));
                self.body(body);
                let Some(Scope::Block(_, is_used)) = self.scopes.pop() else { unreachable!() };
                let goes_on = !self.dead || is_used.get();
                self.jump(&end);
                if goes_on { self.begin(&end); }
            }
            Statement::Loop(body) => {
                let top = self.new_label();
                self.jump(&top);
                self.begin(&top);
                self.scopes.push(Scope::Loop(top.clone()));
                self.body(body);
                self.scopes.pop();
                self.jump(&top);
            }
            Statement::Exit(depth) => {
                let (mut left, mut ended, mut to) = (*depth, Vec::new(), None);
                for scope in self.scopes.iter().rev() {
                    match scope {
                        Scope::Storage(at, size) => ended.push((at.clone(), *size)),
                        Scope::Block(..) | Scope::Loop(_) if left > 0 => left -= 1,
                        Scope::Block(label, is_used) => { is_used.set(true); to = Some(label.clone()); break }
                        Scope::Loop(label) => { to = Some(label.clone()); break }
                    }
                }
                if !self.is_coroutine { for (at, size) in ended { self.perform("llvm.lifetime.end.p0", &format!("i64 {size}, ptr {at}")); } }
                self.jump(&to?);
            }
            Statement::Return(operand) => self.finish(operand)?,
            Statement::Label(n) => { let label = format!("resume{n}"); self.jump(&label); self.begin(&label) }
            Statement::Abort(kind) => self.abort(*kind as u32),
            Statement::Unreachable => { self.out.push_str("  unreachable\n"); self.dead = true }
        }
        Some(())
    }

    // ---- Expressions

    /// A value for this local, whose own bytes may already have it.
    fn rvalue(&mut self, target: Local, rvalue: &Rvalue) -> Option<Val> {
        let (c, home) = { let h = &self.held[target as usize]; (h.c, h.at.clone()) };
        let empty = Val { c, v: V::Empty };
        let of = |s: String| Some(Val { c, v: V::Value(s) });
        match rvalue {
            Rvalue::Operand(o) => self.read(o),
            Rvalue::Unary(..) | Rvalue::Binary(..) | Rvalue::MulAdd(..) | Rvalue::Cast(..) | Rvalue::TruncatingCast(..) | Rvalue::SaturatingCast(..)
            | Rvalue::BitCast(..) | Rvalue::RoundingCast(..) | Rvalue::ChooseBits(..) => { let (s, _) = self.arithmetic(rvalue, None)?; of(s) }
            Rvalue::Construct(ty, variant, fields) => {
                let own = self.concrete(*ty)?;
                let layout = self.unit.types.layout(own)?;
                match self.unit.kind(own)? {
                    Kind::Empty => return Some(empty),
                    Kind::Value(t) => {
                        let mut all = String::from("poison");
                        for (i, f) in fields.iter().enumerate() { let (s, _) = self.value(f)?; all = self.ins(format!("insertelement {} {all}, {} {s}, i64 {i}", t.ll(), ll(t.s))); }
                        return of(all);
                    }
                    Kind::Bytes => {}
                }
                let is_read = fields.iter().any(|o| *o == Operand::Copy(target));
                let at = if is_read { self.scratch(layout.size, layout.align) } else { home };
                for (i, field) in fields.iter().enumerate() {
                    let val = self.read(field)?;
                    if let V::Empty = val.v { continue; }
                    let to = self.moved(&at, layout.field(*variant, i as u64).0);
                    self.store(&to, &val, 1)?;
                }
                if let Some(Some(tag)) = layout.tags.get(*variant as usize) {
                    let to = self.moved(&at, layout.tag.0);
                    writeln!(self.out, "  store i{} {tag}, ptr {to}, align 1", layout.tag.1 * 8).unwrap();
                }
                Some(Val { c, v: V::Bytes(at) })
            }
            Rvalue::Extract(source, variant, index) => {
                let val = self.read(source)?;
                let (by, ty) = self.unit.types.layout(val.c)?.field(*variant, *index as u64);
                match &val.v {
                    V::Empty => Some(Val { c: ty, v: V::Empty }),
                    V::Value(s) => { let Kind::Value(t) = self.unit.kind(val.c)? else { return None }; let s = s.clone(); of(self.ins(format!("extractelement {} {s}, i64 {index}", t.ll()))) }
                    V::Bytes(at) => { let at = self.moved(&at.clone(), by); self.load(&at, ty, 1) }
                }
            }
            Rvalue::VariantOf(source) => {
                let val = self.read(source)?;
                let layout = self.unit.types.layout(val.c)?;
                let at = if let V::Bytes(at) = &val.v { at.clone() } else { String::new() };
                let s = self.variant(&layout, &at, false);
                of(s)
            }
            Rvalue::Load(place) => { let (at, ty, aligned) = self.place(place)?; let align = self.align_at(ty, aligned)?; self.load(&at, ty, align) }
            Rvalue::AddressOf(place) => { let at = self.place(place)?.0; of(at) }
            Rvalue::VariantAt(place) => {
                let (at, ty, aligned) = self.place(place)?;
                let layout = self.unit.types.layout(ty)?;
                let s = self.variant(&layout, &at, aligned);
                of(s)
            }
            Rvalue::SizeOf(ty) => { let own = self.concrete(*ty)?; of(self.size(own)?.to_string()) }
            Rvalue::AlignOf(ty) => { let own = self.concrete(*ty)?; of(self.unit.types.layout(own)?.align.to_string()) }
            Rvalue::SizeFrom(source) | Rvalue::AlignFrom(source) => {
                let by = if matches!(rvalue, Rvalue::SizeFrom(_)) { 0 } else { 8 };
                match self.witness(source)? {
                    Ok(own) => { let l = self.unit.types.layout(own)?; of(if by == 0 { l.size } else { l.align }.to_string()) }
                    Err(at) => { let at = self.moved(&at, by); of(self.ins(format!("load i64, ptr {at}, align 8, !invariant.load !{{}}"))) }
                }
            }
            Rvalue::ConstValue(index) => { let own = self.unit.types.lookup(&self.env, *index)?; of(self.unit.types.as_const(own)?.to_string()) }
            Rvalue::IsSame(a, b) => {
                if let (Ok(a), Ok(b)) = (self.witness(a)?, self.witness(b)?) { return of(((a == b) as u8).to_string()); }
                let (a, b) = (self.witness_address(a)?, self.witness_address(b)?);
                let same = self.ins(format!("icmp eq ptr {a}, {b}"));
                of(self.ins(format!("zext i1 {same} to i8")))
            }
            Rvalue::FunctionPointer(f) => { let s = self.callee(f)?; of(s) }
            Rvalue::CFunctionPointer(_) => of(self.unsupported("a C function's pointer".into())),
            Rvalue::TablePointer(index) => { let own = self.unit.types.lookup(&self.env, *index)?; of(self.unit.table(own)) }
            Rvalue::StaticPointer(id) => of(self.unit.static_symbol(*id)),
            Rvalue::ThreadLocalPointer(id) => {
                self.unit.locals.borrow_mut().insert(*id);
                of(self.intrinsic("llvm.threadlocal.address.p0", "ptr", &format!("ptr @\"local.{:016x}\"", id.0)))
            }
            Rvalue::Intrinsic(name, operands) => self.built_in(target, name, operands),
        }
    }

    /// An operand for `lanes` lanes, where a scalar stands for itself in each.
    fn lanes_of(&mut self, operand: &Operand, lanes: Option<u64>) -> Option<(String, T)> {
        let (s, t) = self.value(operand)?;
        if lanes.is_none() || t.n.is_some() { return Some((s, t)); }
        let wide = T { s: t.s, n: lanes };
        let one = self.ins(format!("insertelement {} poison, {} {s}, i64 0", wide.ll(), ll(t.s)));
        let n = lanes.unwrap();
        Some((self.ins(format!("shufflevector {0} {one}, {0} poison, <{n} x i32> zeroinitializer", wide.ll())), wide))
    }

    /// An operator or a cast, on scalars or on lanes. Gives the scalar type of the result too.
    fn arithmetic(&mut self, rvalue: &Rvalue, lanes: Option<u64>) -> Option<(String, Ty)> {
        Some(match rvalue {
            Rvalue::Operand(o) | Rvalue::ChooseBits(_, o) => { let (s, t) = self.lanes_of(o, lanes)?; (s, t.s) }
            Rvalue::Unary(op, _, a) => { let (a, t) = self.lanes_of(a, lanes)?; self.unary(*op, t, &a) }
            Rvalue::Binary(op, _, a, b) => {
                let (a, t) = self.lanes_of(a, lanes)?;
                let (b, u) = self.lanes_of(b, lanes)?;
                self.binary(*op, t, &a, &b, u.s)
            }
            Rvalue::MulAdd(_, _, a, b, c) => {
                let (a, t) = self.lanes_of(a, lanes)?;
                let (b, c) = (self.lanes_of(b, lanes)?.0, self.lanes_of(c, lanes)?.0);
                (self.mul_add(t, &a, &b, &c), t.s)
            }
            Rvalue::Cast(_, to, o) | Rvalue::TruncatingCast(_, to, o) | Rvalue::SaturatingCast(_, to, o) | Rvalue::BitCast(_, to, o) | Rvalue::RoundingCast(_, _, to, o) => {
                let (a, t) = self.lanes_of(o, lanes)?;
                let to = self.concrete(*to)?;
                let Node::Scalar(to) = *self.unit.types.node(to) else { return None };
                (self.cast(rvalue, t, to, &a), to)
            }
            Rvalue::Intrinsic(Intrinsic::Select(_), o) => {
                let (test, t) = self.lanes_of(&o[0], lanes)?;
                let (a, u) = self.lanes_of(&o[1], lanes)?;
                let (b, _) = self.lanes_of(&o[2], lanes)?;
                let test = self.ins(format!("trunc {} {test} to {}", t.ll(), t.wrap("i1")));
                (self.ins(format!("select {} {test}, {1} {a}, {1} {b}", t.wrap("i1"), u.ll())), u.s)
            }
            other => { self.unsupported(format!("{} in each lane", format!("{other:?}").split('(').next().unwrap())); return None }
        })
    }

    fn built_in(&mut self, target: Local, name: &Intrinsic, operands: &[Operand]) -> Option<Val> {
        let (c, home) = { let h = &self.held[target as usize]; (h.c, h.at.clone()) };
        let empty = Some(Val { c, v: V::Empty });
        let of = |s: String| Some(Val { c, v: V::Value(s) });
        let order = |o: &Ordering, plain: &'static str| if *o == Ordering::SeqCst { "seq_cst" } else { plain };
        match name {
            Intrinsic::Wide(op, pair) => {
                let (_, t) = self.value(&operands[0])?;
                let mut values = Vec::new();
                for o in operands { values.push(self.value(o)?.0); }
                let Some((first, second)) = self.wide(*op, t.s, &values) else { self.unsupported(format!("{op:?}")); return None };
                let own = self.concrete(*pair)?;
                let layout = self.unit.types.layout(own)?;
                for (i, s) in [first, second].into_iter().enumerate() {
                    let (by, ty) = layout.field(0, i as u64);
                    let to = self.moved(&home, by);
                    self.store(&to, &Val { c: ty, v: V::Value(s) }, 1)?;
                }
                Some(Val { c, v: V::Bytes(home) })
            }
            Intrinsic::FunnelShl | Intrinsic::FunnelShr => {
                let (high, t) = self.value(&operands[0])?;
                let (low, _) = self.value(&operands[1])?;
                let (amount, u) = self.value(&operands[2])?;
                of(self.funnel(if matches!(name, Intrinsic::FunnelShl) { "fshl" } else { "fshr" }, t, &high, &low, &amount, u.s))
            }
            Intrinsic::Select(_) => {
                let (test, _) = self.value(&operands[0])?;
                let test = self.ins(format!("trunc i8 {test} to i1"));
                let (a, b) = (self.read(&operands[1])?, self.read(&operands[2])?);
                match (&a.v, &b.v) {
                    (V::Empty, _) => empty,
                    (V::Value(x), V::Value(y)) => { let Kind::Value(t) = self.unit.kind(a.c)? else { return None }; of(self.ins(format!("select i1 {test}, {0} {x}, {0} {y}", t.ll()))) }
                    (V::Bytes(x), V::Bytes(y)) => { let at = self.ins(format!("select i1 {test}, ptr {x}, ptr {y}")); Some(Val { c, v: V::Bytes(at) }) }
                    _ => None,
                }
            }
            Intrinsic::Repeat(ty) => {
                let own = self.concrete(*ty)?;
                let layout = self.unit.types.layout(own)?;
                if layout.size == 0 { return empty; }
                let Parts::Elements(element, size, count) = layout.parts else { return None };
                let val = self.read(&operands[0])?;
                match &val.v {
                    V::Value(s) if size == 1 || matches!(s.as_str(), "0" | "null") => {
                        let byte = if size == 1 { s.clone() } else { "0".into() };
                        self.perform("llvm.memset.p0.i64", &format!("ptr {home}, i8 {byte}, i64 {}, i1 false", layout.size));
                    }
                    _ => {
                        let counter = self.scratch(8, 8);
                        writeln!(self.out, "  store i64 0, ptr {counter}").unwrap();
                        let (top, end) = (self.new_label(), self.new_label());
                        self.jump(&top);
                        self.begin(&top);
                        let i = self.ins(format!("load i64, ptr {counter}"));
                        let to = self.ins(format!("getelementptr [{size} x i8], ptr {home}, i64 {i}"));
                        self.store(&to, &Val { c: element, v: val.v.clone() }, 1)?;
                        let next = self.ins(format!("add i64 {i}, 1"));
                        writeln!(self.out, "  store i64 {next}, ptr {counter}").unwrap();
                        let more = self.ins(format!("icmp ult i64 {next}, {count}"));
                        writeln!(self.out, "  br i1 {more}, label %{top}, label %{end}").unwrap();
                        self.begin(&end);
                    }
                }
                Some(Val { c, v: V::Bytes(home) })
            }
            Intrinsic::BlackBox(_) => self.read(&operands[0]),
            Intrinsic::Transmute(_, to) => {
                let val = self.read(&operands[0])?;
                let own = self.concrete(*to)?;
                if let (V::Value(s), Kind::Value(from), Kind::Value(to)) = (&val.v, self.unit.kind(val.c)?, self.unit.kind(own)?) {
                    if from.ll() == to.ll() { return of(s.clone()); }
                }
                if self.unit.kind(own)? == Kind::Empty { return empty; }
                let at = self.in_memory(&val)?;
                self.load(&at, own, 1)
            }
            Intrinsic::Prefetch | Intrinsic::SpinLoop => { if let Intrinsic::SpinLoop = name { self.out.push_str("  call void asm sideeffect \"isb sy\", \"\"()\n"); } empty }
            Intrinsic::Offset => { let (p, n) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0); of(self.ins(format!("getelementptr i8, ptr {p}, i64 {n}"))) }
            Intrinsic::Distance => {
                let (a, b) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0);
                let (a, b) = (self.ins(format!("ptrtoint ptr {a} to i64")), self.ins(format!("ptrtoint ptr {b} to i64")));
                of(self.ins(format!("sub i64 {a}, {b}")))
            }
            Intrinsic::Addr | Intrinsic::ExposeProvenance => { let p = self.value(&operands[0])?.0; of(self.ins(format!("ptrtoint ptr {p} to i64"))) }
            Intrinsic::WithAddr => {
                let (p, n) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0);
                let own = self.ins(format!("ptrtoint ptr {p} to i64"));
                let by = self.ins(format!("sub i64 {n}, {own}"));
                of(self.ins(format!("getelementptr i8, ptr {p}, i64 {by}")))
            }
            Intrinsic::WithExposedProvenance => { let n = self.value(&operands[0])?.0; of(self.ins(format!("inttoptr i64 {n} to ptr"))) }
            Intrinsic::MapPages => { let n = self.value(&operands[0])?.0; of(self.intrinsic("rattle_map_pages", "ptr", &format!("i64 {n}"))) }
            Intrinsic::UnmapPages => { let (p, n) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0); self.perform("rattle_unmap_pages", &format!("ptr {p}, i64 {n}")); empty }
            Intrinsic::RemapPages => {
                let (p, n, m) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0, self.value(&operands[2])?.0);
                of(self.intrinsic("rattle_remap_pages", "ptr", &format!("ptr {p}, i64 {n}, i64 {m}")))
            }
            Intrinsic::AtomicLoad(o, _) => {
                let (p, _) = self.value(&operands[0])?;
                let Kind::Value(t) = self.unit.kind(c)? else { return None };
                of(self.ins(format!("load atomic {}, ptr {p} {}, align {}", t.ll(), order(o, "acquire"), self.size(c)?)))
            }
            Intrinsic::AtomicStore(o, _) => {
                let (p, _) = self.value(&operands[0])?;
                let (s, t) = self.value(&operands[1])?;
                let align = { let own = self.unit.types.scalar(t.s); self.size(own)? };
                writeln!(self.out, "  store atomic {} {s}, ptr {p} {}, align {align}", t.ll(), order(o, "release")).unwrap();
                empty
            }
            Intrinsic::Swap(o, _) => {
                let (p, _) = self.value(&operands[0])?;
                let (s, t) = self.value(&operands[1])?;
                of(self.ins(format!("atomicrmw xchg ptr {p}, {} {s} {}", t.ll(), order(o, "acq_rel"))))
            }
            Intrinsic::CompareExchange(o, _) => {
                let (p, _) = self.value(&operands[0])?;
                let (old, t) = self.value(&operands[1])?;
                let (new, _) = self.value(&operands[2])?;
                let pair = self.ins(format!("cmpxchg ptr {p}, {0} {old}, {0} {new} {1} {2}", t.ll(), order(o, "acq_rel"), order(o, "acquire")));
                of(self.ins(format!("extractvalue {{ {}, i1 }} {pair}, 0", t.ll())))
            }
            Intrinsic::Fetch(op, o, _) => {
                let (p, _) = self.value(&operands[0])?;
                let (s, t) = self.value(&operands[1])?;
                let Kind::Value(own) = self.unit.kind(c)? else { return None };
                let signed = matches!(t.s, Ty::Int(i) if i.is_signed());
                let how = match op {
                    BinaryOp::Add(_) => "add", BinaryOp::Sub(_) => "sub", BinaryOp::BitAnd => "and", BinaryOp::BitOr => "or", BinaryOp::BitXor => "xor",
                    BinaryOp::BitNand if t.s != Ty::Bool => "nand",
                    BinaryOp::Min(_) => if signed { "min" } else { "umin" }, BinaryOp::Max(_) => if signed { "max" } else { "umax" },
                    _ => { self.unsupported(format!("an atomic {op:?}")); return None }
                };
                let old = self.ins(format!("atomicrmw {how} ptr {p}, {} {s} {}", t.ll(), order(o, "acq_rel")));
                of(if own.ll() == "ptr" { self.ins(format!("inttoptr i64 {old} to ptr")) } else { old })
            }
            Intrinsic::Fence => { self.out.push_str("  fence seq_cst\n"); empty }
            Intrinsic::Spawn => {
                let (f, p, n) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0, self.value(&operands[2])?.0);
                of(self.intrinsic("rattle_spawn", "i8", &format!("ptr {f}, ptr {p}, i64 {n}")))
            }
            Intrinsic::Wait => {
                let (p, expected) = (self.value(&operands[0])?.0, self.value(&operands[1])?.0);
                let (has, n) = match operands.get(2) { Some(o) => (1, self.value(o)?.0), None => (0, "0".into()) };
                self.perform("rattle_wait", &format!("ptr {p}, i32 {expected}, i32 {has}, i64 {n}"));
                empty
            }
            Intrinsic::Wake => {
                let p = self.value(&operands[0])?.0;
                let n = match operands.get(1) { Some(o) => self.value(o)?.0, None => "-1".into() };
                self.perform("rattle_wake", &format!("ptr {p}, i32 {n}"));
                empty
            }
            Intrinsic::SystemCall(call) => {
                let mut list = Vec::new();
                for o in operands {
                    let (s, t) = self.value(o)?;
                    list.push(match t.s {
                        Ty::RawPointer | Ty::NonNull => self.ins(format!("ptrtoint ptr {s} to i64")),
                        Ty::Int(IntTy::U64 | IntTy::I64) => s,
                        Ty::Int(i) if i.is_signed() => self.ins(format!("sext {} {s} to i64", t.ll())),
                        _ => self.ins(format!("zext {} {s} to i64", t.ll())),
                    });
                }
                let name = call.0.as_str();
                if !self.unit.supported_calls.contains(name) {
                    self.unit.problem(format!("no system call {name}"));
                    return of("-38".into());
                }
                let list = list.iter().map(|s| format!("i64 {s}")).collect::<Vec<_>>().join(", ");
                of(self.intrinsic(&format!("rattle_sys_{name}"), "i64", &list))
            }
        }
    }

    // ---- Vectors

    /// The active lanes, as a vector of `i1`.
    fn mask(&mut self, mask: &Mask, n: u64) -> Option<String> {
        let i1 = format!("<{n} x i1>");
        Some(match mask {
            Mask::TrueLanes(o) => { let (s, t) = self.lanes_of(o, Some(n))?; self.ins(format!("trunc {} {s} to {i1}", t.ll())) }
            Mask::TopBits(o) => { let (s, t) = self.lanes_of(o, Some(n))?; self.ins(format!("icmp slt {} {s}, zeroinitializer", t.ll())) }
            Mask::SetBits(o) => {
                let (s, t) = self.value(o)?;
                let own = self.size(self.unit.types.scalar(t.s))? * 8;
                let s = if own == n { s } else { self.ins(format!("{} i{own} {s} to i{n}", if own > n { "trunc" } else { "zext" })) };
                self.ins(format!("bitcast i{n} {s} to {i1}"))
            }
            Mask::FirstLanes(_) => { self.unsupported("a mask of the first lanes".into()); return None }
        })
    }

    fn vector(&mut self, target: Local, op: &VectorOp) -> Option<()> {
        let (c, home) = { let h = &self.held[target as usize]; (h.c, h.at.clone()) };
        let kind = self.unit.kind(c)?;
        let own = match kind { Kind::Value(t) => t, _ => T::one(U64) };
        let lanes = own.n;
        let r = match op {
            VectorOp::EachLane(rvalue) => self.arithmetic(rvalue, lanes)?.0,
            VectorOp::AllOnesIf(rvalue) => {
                let (s, _) = self.arithmetic(rvalue, lanes)?;
                let test = self.ins(format!("trunc {} {s} to {}", own.wrap("i8"), own.wrap("i1")));
                self.ins(format!("sext {} {test} to {}", own.wrap("i1"), own.ll()))
            }
            VectorOp::LaneIndices => format!("<{}>", (0..lanes?).map(|i| format!("{} {i}", ll(own.s))).collect::<Vec<_>>().join(", ")),
            VectorOp::Select(mask, a, b) => {
                let mask = self.mask(mask, lanes?)?;
                let (a, b) = (self.lanes_of(a, lanes)?.0, self.lanes_of(b, lanes)?.0);
                self.ins(format!("select {} {mask}, {1} {a}, {1} {b}", own.wrap("i1"), own.ll()))
            }
            VectorOp::Fold(op, start, source) => {
                let (mut so_far, _) = self.value(start)?;
                let (s, t) = self.value(source)?;
                for lane in 0..t.n? {
                    let next = self.ins(format!("extractelement {} {s}, i64 {lane}", t.ll()));
                    so_far = self.binary(*op, T::one(t.s), &so_far, &next, t.s).0;
                }
                so_far
            }
            VectorOp::GetLane(source, index) => {
                let ((s, t), (i, u)) = (self.value(source)?, self.value(index)?);
                self.ins(format!("extractelement {} {s}, {} {i}", t.ll(), u.ll()))
            }
            VectorOp::SetLane(source, index, new) => {
                let ((s, t), (i, u), (new, v)) = (self.value(source)?, self.value(index)?, self.value(new)?);
                self.ins(format!("insertelement {} {s}, {} {new}, {} {i}", t.ll(), v.ll(), u.ll()))
            }
            VectorOp::Shuffle(a, b, indices) => {
                let ((a, t), (b, _)) = (self.value(a)?, self.value(b)?);
                let list = indices.iter().map(|i| format!("i32 {i}")).collect::<Vec<_>>().join(", ");
                self.ins(format!("shufflevector {0} {a}, {0} {b}, <{1} x i32> <{list}>", t.ll(), indices.len()))
            }
            VectorOp::Swizzle(None, table, indices) => {
                let ((table, t), (indices, u)) = (self.value(table)?, self.value(indices)?);
                if t.ll() == "<16 x i8>" && u.ll() == "<16 x i8>" {
                    self.intrinsic("llvm.aarch64.neon.tbl1.v16i8", "<16 x i8>", &format!("<16 x i8> {table}, <16 x i8> {indices}"))
                } else {
                    let mut all = String::from("poison");
                    let (n, width) = (t.n?, ll(u.s));
                    for lane in 0..lanes? {
                        let i = self.ins(format!("extractelement {} {indices}, i64 {lane}", u.ll()));
                        let i = if width == "i64" { i } else { self.ins(format!("zext {width} {i} to i64")) };
                        let inside = self.ins(format!("icmp ult i64 {i}, {n}"));
                        let i = self.ins(format!("select i1 {inside}, i64 {i}, i64 0"));
                        let x = self.ins(format!("extractelement {} {table}, i64 {i}", t.ll()));
                        let x = self.ins(format!("select i1 {inside}, {0} {x}, {0} 0", ll(t.s)));
                        all = self.ins(format!("insertelement {} {all}, {} {x}, i64 {lane}", own.ll(), ll(t.s)));
                    }
                    all
                }
            }
            VectorOp::ToBools(mask) => { let mask = self.mask(mask, lanes?)?; self.ins(format!("zext {} {mask} to {}", own.wrap("i1"), own.ll())) }
            VectorOp::ToBitmask(source) => {
                let (s, t) = self.value(source)?;
                let n = t.n?;
                let bits = if t.s == Ty::Bool { self.ins(format!("trunc {} {s} to {}", t.ll(), t.wrap("i1"))) } else { self.ins(format!("icmp slt {} {s}, zeroinitializer", t.ll())) };
                let bits = self.ins(format!("bitcast <{n} x i1> {bits} to i{n}"));
                if n == 64 { bits } else { self.ins(format!("zext i{n} {bits} to i64")) }
            }
            VectorOp::FromArray(source) | VectorOp::ToArray(source) => {
                let val = self.read(source)?;
                let at = self.in_memory(&val)?;
                let loaded = self.load(&at, c, 1)?;
                return self.set(target, loaded);
            }
            VectorOp::Reinterpret(source) => {
                let (s, t) = self.value(source)?;
                self.ins(format!("bitcast {} {s} to {}", t.ll(), own.ll()))
            }
            other => { self.unsupported(format!("the vector operation {}", format!("{other:?}").split('(').next().unwrap())); return None }
        };
        let _ = home;
        self.set_value(target, r)
    }
}
