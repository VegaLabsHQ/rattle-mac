//! Calls of C, and the functions that C calls. How C passes each value is in `c/form.rs`.

use super::{Fun, Held, Kind, V, Val};
use crate::c::Callee;
use crate::c::form::Form;
use crate::c::record::{Crossing, Role, adapter_of};
use crate::emit::{Definition, Unit};
use crate::file::Defined;
use crate::mir::{Function, FunctionRef, ItemId, Local, Operand, Ty};
use crate::types::{C, Known, Layout, refused};

/// Where a slice has its address and its length, which are two values for C.
const SLICE: [(u64, &str); 2] = [(0, "ptr"), (8, "i64")];

/// What an empty slice gets for an address that C left null. It is aligned for any type. This is `DANGLING` in
/// `compiler/backend/abi/ffi/adapters/src/code.rt`.
const DANGLING: &str = "inttoptr (i64 4096 to ptr)";

/// An argument for C. LLVM isn't told of one with no bytes, but C counts it.
#[derive(Default)]
struct Argument {
    /// This is empty if it has no bytes.
    ty: String,
    /// What follows its type.
    attributes: String,
    value: String,
}

/// What follows the type of the address that a result of this layout goes to.
fn result_attributes(layout: &Layout) -> String {
    let (size, align) = (layout.size, layout.align);
    format!(" sret([{size} x i8]) align {align}")
}

impl<'u, 'a> Fun<'u, 'a> {
    // ---- Calls of C

    /// Makes this call if it is one of C, and says whether it is.
    pub(super) fn call_c(
        &mut self,
        target: Local,
        named: &FunctionRef,
        operands: &[Operand],
    ) -> Known<bool> {
        let unit = self.unit;
        let id = match named {
            FunctionRef::Function(id, _) => *id,
            FunctionRef::IndirectC(pointer) => {
                let (address, _) = self.value(pointer)?;
                let named = None;
                let vals = self.read_all(operands)?;
                self.perform_call_of_c(target, &Callee { address, named }, &vals)?;
                return Ok(true);
            }
            FunctionRef::Method(..) | FunctionRef::Indirect(_) => return Ok(false),
        };
        let Some(crossing) = unit.types.program.border.called(id) else {
            if id == adapter_of(self.name) {
                return refused("it calls C, but no record says how");
            }
            return Ok(false);
        };
        let vals = self.read_all(operands)?;
        let result = self.held(target)?.c;
        self.check_crossing(crossing, &vals, result)?;
        let (callee, vals) = match crossing.role {
            Role::Import | Role::ShimImport => (unit.imported(crossing)?, &vals[..]),
            Role::CallOfPointer => {
                let Some((pointer, vals)) = vals.split_first() else {
                    return refused("it calls its first argument, but has none");
                };
                if self.size(pointer.c)? != 8 {
                    return refused("it calls its first argument, which isn't a pointer");
                }
                let address = self.load_as("ptr", pointer)?;
                let named = None;
                (Callee { address, named }, vals)
            }
            Role::Entry | Role::ThreadEnd => {
                return refused("it calls C, but its record says that C calls it");
            }
        };
        for val in vals {
            unit.check_value_for_c(val.c)?;
        }
        unit.check_value_for_c(result)?;
        self.perform_call_of_c(target, &callee, vals)?;
        Ok(true)
    }

    fn read_all(&mut self, operands: &[Operand]) -> Known<Vec<Val>> {
        operands.iter().map(|operand| self.read(operand)).collect()
    }

    /// Fails unless a call is as the record says. Which types depend on generic arguments is only known here.
    fn check_crossing(&self, crossing: &'a Crossing, vals: &[Val], result: C) -> Known<()> {
        let (types, header) = (&self.unit.types, &crossing.header);
        let (given, wanted) = (vals.len(), header.parameters.len());
        if given != wanted {
            return refused(format!(
                "it calls C with {given} values, but its record has {wanted}"
            ));
        }
        for (val, is_slice) in vals.iter().zip(&crossing.slices) {
            if self.unit.is_slice(val.c) != *is_slice {
                let name = types.name(val.c);
                return refused(format!(
                    "its record is wrong about whether `{name}` is a slice"
                ));
            }
        }
        if header.generics.parameter_count > 0 {
            return Ok(());
        }
        let env = types.env(&header.generics, &[])?;
        for (ty, val) in header.parameters.iter().zip(vals) {
            types.check_alike(types.resolve(&env, *ty)?, val.c)?;
        }
        types.check_alike(types.resolve(&env, header.result)?, result)
    }

    fn perform_call_of_c(&mut self, target: Local, callee: &Callee, vals: &[Val]) -> Known<()> {
        let Held { c, at: home, .. } = self.held(target)?;
        let (form, layout) = (self.unit.form(c)?, self.unit.types.layout(c)?);
        let mut arguments = Vec::new();
        for val in vals {
            self.pass_to_c(&mut arguments, val)?;
        }
        let mut named = callee.named;
        if let Some(named) = named {
            self.widen_unnamed(&callee.address, named, &mut arguments)?;
        }
        if form == Form::Memory {
            let address = Argument {
                ty: "ptr".into(),
                attributes: result_attributes(layout),
                value: home.clone(),
            };
            arguments.insert(0, address);
            named = named.map(|count| count + 1);
        }
        let has_bytes = |it: &&Argument| !it.ty.is_empty();
        // LLVM has to be told where the arguments with no names start.
        let types = named.map_or(String::new(), |count| {
            let types = arguments[..count].iter().filter(has_bytes);
            let mut types: Vec<&str> = types.map(|it| it.ty.as_str()).collect();
            types.push("...");
            format!(" ({})", types.join(", "))
        });
        let written = |it: &Argument| format!("{}{} {}", it.ty, it.attributes, it.value);
        let list: Vec<String> = arguments.iter().filter(has_bytes).map(written).collect();
        let (ty, list) = (form.result_type(layout.size), list.join(", "));
        // That a function has the name of one that LLVM knows says nothing of what it does.
        let call = format!("call {ty}{types} {}({list}) nobuiltin", callee.address);
        match form {
            Form::Nothing | Form::Memory => self.line(call),
            // C says that it has widened a small number, but nothing here depends on that.
            Form::Scalar(Ty::Bool) => {
                let bit = self.ins(call);
                self.store_bool(&home, &bit);
            }
            Form::Words(count) if count > 1 => {
                let words = self.ins(call);
                self.store_words(&home, &words, count, layout.size);
            }
            _ => {
                let value = self.ins(call);
                self.line(format_args!("store {ty} {value}, ptr {home}, align 1"));
            }
        }
        if !layout.inhabited {
            self.unreachable();
        }
        Ok(())
    }

    /// Adds a value to the arguments of a call of C.
    fn pass_to_c(&mut self, arguments: &mut Vec<Argument>, val: &Val) -> Known<()> {
        if self.unit.is_slice(val.c) {
            let at = self.in_memory(val)?;
            for (by, ty) in SLICE {
                let from = self.moved(&at, by);
                arguments.push(Argument {
                    ty: ty.into(),
                    attributes: String::new(),
                    value: self.ins(format_args!("load {ty}, ptr {from}, align 1")),
                });
            }
            return Ok(());
        }
        let form = self.unit.form(val.c)?;
        let Some(ty) = form.argument_type() else {
            arguments.push(Argument::default());
            return Ok(());
        };
        let value = match form {
            Form::Memory => {
                // C may change what it is given.
                let layout = self.unit.types.layout(val.c)?;
                let own = self.scratch(layout.size, layout.align);
                self.store(&own, val, 1)?;
                own
            }
            Form::Words(count) => self.words_of(val, count)?,
            _ => self.load_as(&ty, val)?,
        };
        arguments.push(Argument {
            ty,
            attributes: form.extension().into(),
            value,
        });
        Ok(())
    }

    /// A value as another type of its size, or a `bool` as its only bit.
    fn load_as(&mut self, ty: &str, val: &Val) -> Known<String> {
        if let (V::Value(s), Kind::Value(own)) = (&val.v, self.unit.kind(val.c)?) {
            if own.ll() == ty {
                return Ok(s.clone());
            }
            if ty == "i1" {
                return Ok(self.ins(format_args!("trunc i8 {s} to i1")));
            }
        }
        let at = self.in_memory(val)?;
        Ok(self.ins(format_args!("load {ty}, ptr {at}, align 1")))
    }

    /// Widens the arguments that have no names, as C does.
    fn widen_unnamed(
        &mut self,
        callee: &str,
        named: usize,
        arguments: &mut [Argument],
    ) -> Known<()> {
        let given = arguments.len();
        let Some((_, others)) = arguments.split_at_mut_checked(named) else {
            return refused(format!(
                "`{callee}` is given {given} arguments, but {named} of its own have names"
            ));
        };
        for argument in others {
            let (how, to) = match (argument.ty.as_str(), argument.attributes.as_str()) {
                ("i1" | "i8" | "i16", " signext") => ("sext", "i32"),
                ("i1" | "i8" | "i16", _) => ("zext", "i32"),
                ("float", _) => ("fpext", "double"),
                _ => continue,
            };
            let Argument { ty, value, .. } = argument;
            let value = self.ins(format_args!("{how} {ty} {value} to {to}"));
            *argument = Argument {
                ty: to.into(),
                attributes: String::new(),
                value,
            };
        }
        Ok(())
    }

    fn store_bool(&mut self, to: &str, bit: &str) {
        let byte = self.ins(format_args!("zext i1 {bit} to i8"));
        self.line(format_args!("store i8 {byte}, ptr {to}, align 1"));
    }

    // ---- Functions that C calls

    /// Translates the function that C calls in place of one of the program's. It takes and gives values as C does, and
    /// calls the other in between. The runtime makes the thread ready first, and is told of the call's end.
    pub(crate) fn translate_entry(unit: &'u Unit<'a>, found: &'a Defined) -> Definition {
        let body = |fun: &mut Self, function: &'a Function| fun.enter(found.id, function);
        Self::define(unit, found, &[], Self::signature_for_c, body)
    }

    /// How C passes its values.
    fn signature_for_c(&mut self, function: &'a Function) -> Known<()> {
        let result = self.concrete(function.result)?;
        let (form, layout) = (self.unit.form(result)?, self.unit.types.layout(result)?);
        // C counts on a small number being widened.
        let ty = form.result_type(layout.size);
        self.result_type = format!("{} {ty}", form.extension()).trim_start().into();
        if form == Form::Memory {
            let ty = format!("ptr{}", result_attributes(layout));
            self.parameters.push((ty, "%ret".into()));
        }
        for (index, ty) in function.parameters.iter().enumerate() {
            let c = self.concrete(*ty)?;
            if self.unit.is_slice(c) {
                let named = |(part, (_, ty)): (usize, (u64, &str))| {
                    (ty.to_string(), format!("%a{index}.{part}"))
                };
                self.parameters
                    .extend(SLICE.into_iter().enumerate().map(named));
            } else if let Some(ty) = self.unit.form(c)?.parameter_type() {
                self.parameters.push((ty, format!("%a{index}")));
            }
        }
        Ok(())
    }

    /// Calls the function with this id for C.
    fn enter(&mut self, id: ItemId, function: &'a Function) -> Known<()> {
        let program = self.unit.program_symbol();
        let open = self.intrinsic("rattle_enter", "ptr", &[("ptr", program)]);
        for (index, ty) in function.parameters.iter().enumerate() {
            let c = self.concrete(*ty)?;
            let at = self.receive_from_c(c, &format!("%a{index}"))?;
            let kind = self.unit.kind(c)?;
            self.held.push(Held { c, kind, at });
        }
        let result = self.concrete(function.result)?;
        let (form, layout) = (self.unit.form(result)?, self.unit.types.layout(result)?);
        let at = if form == Form::Memory {
            "%ret".into()
        } else {
            self.scratch(layout.size.max(1), layout.align.max(8))
        };
        let kind = self.unit.kind(result)?;
        self.held.push(Held {
            c: result,
            kind,
            at,
        });

        let target = function.parameters.len() as Local;
        let operands: Vec<Operand> = (0..target).map(Operand::Copy).collect();
        self.call(target, &FunctionRef::Function(id, Vec::new()), &operands)?;
        if self.dead {
            return Ok(());
        }
        let count = self.ins(format_args!("load i64, ptr {open}, align 8"));
        let left = self.ins(format_args!("add i64 {count}, -1"));
        self.line(format_args!("store i64 {left}, ptr {open}, align 8"));
        let val = self.read(&Operand::Copy(target))?;
        let ty = form.result_type(layout.size);
        let given = match form {
            Form::Nothing | Form::Memory => String::new(),
            Form::Words(count) if count > 1 => self.words_of(&val, count)?,
            _ => self.load_as(&ty, &val)?,
        };
        self.line(format!("ret {ty} {given}").trim_end());
        self.dead = true;
        Ok(())
    }

    /// Where the bytes of a parameter are that C has passed with this name.
    fn receive_from_c(&mut self, c: C, given: &str) -> Known<String> {
        let (form, layout) = (self.unit.form(c)?, self.unit.types.layout(c)?);
        if form == Form::Memory {
            // What this is the address of is no longer C's.
            return Ok(given.into());
        }
        let home = self.scratch(layout.size.max(1), layout.align.max(8));
        if self.unit.is_slice(c) {
            let is_null = self.ins(format_args!("icmp eq ptr {given}.0, null"));
            let address = self.ins(format_args!(
                "select i1 {is_null}, ptr {DANGLING}, ptr {given}.0"
            ));
            self.line(format_args!("store ptr {address}, ptr {home}, align 1"));
            let to = self.moved(&home, SLICE[1].0);
            self.line(format_args!("store i64 {given}.1, ptr {to}, align 1"));
            return Ok(home);
        }
        match form {
            Form::Nothing | Form::Memory => {}
            // C says that it has widened a small number, but nothing here depends on that.
            Form::Scalar(Ty::Bool) => {
                let bit = self.ins(format_args!("trunc i8 {given} to i1"));
                self.store_bool(&home, &bit);
            }
            Form::Words(count) => self.store_words(&home, given, count, layout.size),
            _ => {
                let ty = form.argument_type().expect("only nothing has no type");
                self.line(format_args!("store {ty} {given}, ptr {home}, align 1"));
            }
        }
        Ok(home)
    }
}
