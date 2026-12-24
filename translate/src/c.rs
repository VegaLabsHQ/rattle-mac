//! The border with C: what is called there and by which address, and what C calls here.
//!
//! A function that the program imports has a body in MIR, which calls C by an id that no function has. The crate's
//! file has a record of each function at the border, which says what that call is of. The official linker writes code
//! that goes from one convention to the other. Here the call itself is one of C's, so there is no such code.

pub(crate) mod export;
pub(crate) mod form;
pub(crate) mod record;
pub(crate) mod variadic;

use crate::body::Fun;
use crate::collect::Start;
use crate::emit::Unit;
use crate::mir::{ItemId, Static};
use crate::modules::Record;
use crate::names::{CLEAR_LOCALS, PROGRAM};
use crate::types::{Known, refused};
use record::{Crossing, Role, pointed};
use std::fmt::Write;
use variadic::named_arguments;

/// A function of C that is called.
pub(crate) struct Callee {
    pub(crate) address: String,
    /// How many of its arguments have names, if it takes any number of them.
    pub(crate) named: Option<usize>,
}

/// The global with this name. It is written in only one way, since what a module has to declare is found by its text.
pub(crate) fn global(name: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._$".contains(c);
    if name.chars().all(is_plain) && !name.starts_with(|c: char| c.is_ascii_digit()) {
        return format!("@{name}");
    }
    let mut out = String::from("@\"");
    for byte in name.bytes() {
        if (b' '..=b'~').contains(&byte) && !b"\"\\".contains(&byte) {
            out.push(char::from(byte));
        } else {
            write!(out, "\\{byte:02X}").expect("a string takes any text");
        }
    }
    out + "\""
}

impl Unit<'_> {
    /// The address of the function that C has by this name.
    fn function_of_c(&self, name: &str) -> Known<String> {
        // LLVM keeps the names that start like this for functions of its own.
        if name.is_empty() || name.contains('\0') || name.starts_with("llvm.") {
            return refused(format!("C can't have a function with the name {name:?}"));
        }
        // A crate may import what another one exports.
        let mut exports = self.types.program.border.exports();
        if let Some((id, _)) = exports.find(|(_, own)| *own == name) {
            return self.pointer_for_c(id);
        }
        let symbol = global(name);
        // Several imports may give one function different types, so its declaration has none. Each call has its own.
        self.declare(symbol.as_str(), format!("declare void {symbol}(...)"));
        Ok(symbol)
    }

    /// What the import with this record calls.
    pub(crate) fn imported(&self, crossing: &Crossing) -> Known<Callee> {
        let symbol = crossing.symbol.as_deref().unwrap_or_default();
        let named = named_arguments(symbol, self.types.program.variadics)?;
        let address = self.function_of_c(symbol)?;
        Ok(Callee { address, named })
    }

    /// The address that C calls a function by.
    pub(crate) fn pointer_for_c(&self, id: ItemId) -> Known<String> {
        let program = self.types.program;
        if let Some(crossing) = program.border.of(id)
            && matches!(crossing.role, Role::Import | Role::ShimImport)
        {
            let Callee { address, named } = self.imported(crossing)?;
            // The type of a pointer has no place for how many arguments have names.
            if named.is_some() {
                return refused(format!(
                    "a pointer to `{address}` isn't supported, since that takes any number of arguments"
                ));
            }
            return Ok(address);
        }
        let name = program.name(id);
        let function = program.functions.get(&id);
        match function.and_then(|found| found.function.as_ref()) {
            Some(it) if it.generics.parameter_count == 0 => Ok(self.entry_symbol(id)),
            Some(_) => refused(format!(
                "C can't have a pointer to `{name}`, which is generic"
            )),
            None => refused(format!("no body is given for `{name}`")),
        }
    }

    /// The code that a static stands for, if the compiler made it for a pointer of C's.
    pub(crate) fn code_of_static(&self, found: &Static) -> Known<Option<String>> {
        let is_for_c = |it: &Crossing| matches!(it.role, Role::Import | Role::Entry);
        let border = &self.types.program.border;
        match pointed(found) {
            Some(function) if border.of(function).is_some_and(is_for_c) => {
                self.pointer_for_c(function).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Translates the function that C calls in place of one of the program's.
    pub(crate) fn define_entry(&self, id: ItemId) -> Record {
        let program = self.types.program;
        let definition = Fun::translate_entry(self, program.functions[&id]);
        let placing = self.place(id, self.entry_hash(id));
        let attributes = self.function_attributes();
        let is_exported = program.border.export(id).is_some();
        let linkage = if is_exported { "" } else { "hidden " };
        self.record_function(
            self.entry_symbol(id),
            placing,
            linkage,
            &attributes,
            definition,
        )
    }

    /// Finds the functions that C calls by names of their own. Nothing in the program may call them.
    pub(crate) fn find_exports(&self) {
        for (id, _) in self.types.program.border.exports() {
            if let Err(lack) = self.pointer_for_c(id) {
                self.refuse(&self.types.program.name(id), &self.reason(lack));
            }
        }
    }

    /// Writes what the runtime has to know of a program that C calls.
    pub(crate) fn define_program(&self) -> Known<Record> {
        let drop_locals = match self.types.program.border.thread_end() {
            // It takes and gives nothing, so C can call it as it is.
            Some(id) => self.function(id, Vec::new())?,
            None => "null".into(),
        };
        let is_library = u8::from(matches!(self.found.start, Start::Library(_)));
        let ty = "{ ptr, ptr, i8 }";
        let text = format!(
            "{PROGRAM} = hidden constant {ty} {{ ptr {drop_locals}, ptr {CLEAR_LOCALS}, i8 {is_library} }}, align 8\n"
        );
        let declaration = format!("{PROGRAM} = external hidden constant {ty}, align 8");
        Ok(self.record(PROGRAM.into(), self.beside_start(), declaration, text))
    }

    /// Writes the function that makes each of these thread locals what it is in a new thread. These are all that the
    /// program has.
    pub(crate) fn define_clearing(&self, locals: &[ItemId]) -> Record {
        let mut lines: Vec<(String, u64, u64)> = Vec::new();
        for id in locals {
            let (size, align) = self.thread_local_extent(*id);
            lines.push((self.thread_local_symbol(*id), size, align));
        }
        // They were found in another order each time.
        lines.sort();
        let (address, clear) = ("llvm.threadlocal.address.p0", "llvm.memset.p0.i64");
        let mut body = String::new();
        for (number, (symbol, size, align)) in lines.iter().enumerate() {
            writeln!(
                body,
                "  %l{number} = call ptr @{address}(ptr {symbol})\n  \
                 call void @{clear}(ptr align {align} %l{number}, i8 0, i64 {size}, i1 false)"
            )
            .expect("a string takes any text");
        }
        self.declare(
            format!("@{address}"),
            format!("declare ptr @{address}(ptr)"),
        );
        self.declare(
            format!("@{clear}"),
            format!("declare void @{clear}(ptr, i8, i64, i1)"),
        );
        let attributes = self.function_attributes();
        let text = format!(
            "define hidden void {CLEAR_LOCALS}() {attributes} {{\n{body}  ret void\n}}\n\n"
        );
        let declaration = format!("declare hidden void {CLEAR_LOCALS}() nounwind");
        self.record(CLEAR_LOCALS.into(), self.beside_start(), declaration, text)
    }
}
