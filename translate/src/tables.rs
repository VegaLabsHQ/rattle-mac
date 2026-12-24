//! The tables of witnesses, which let code use a type that it doesn't know.
//!
//! A table's address is that of its first method. Below there, from the address down, are its parts, its number
//! among the tables of its trait, and its constants. A part that is a type is the address of its size and
//! alignment. One that is a witness is its table's. A constant is the address of its value.
//!
//! What no code reads from a table is left out, but its place stays.

use crate::emit::{Unit, offset};
use crate::mir::{ImplConstant, ItemId};
use crate::names::TOO_DEEP;
use crate::types::{C, Known, Lack, Node, misfit, refused};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Something that code reads from tables when the program runs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Use {
    /// The method at this position in a trait.
    Method(ItemId, u32),
    /// The part at this position. It is noted for all traits at once.
    Part(u32),
    /// The constant at this position in a trait.
    Constant(ItemId, u32),
    /// Which of a trait's tables it is.
    Number(ItemId),
}

/// How many words below a table's address a part is.
pub(crate) fn word_of_part(index: u32) -> u64 {
    u64::from(index) + 1
}

/// The same for the table's number, if its trait has this many parts.
pub(crate) fn word_of_number(parts: u64) -> u64 {
    parts + 1
}

/// The same for a constant.
pub(crate) fn word_of_constant(parts: u64, index: u32) -> u64 {
    parts + 2 + u64::from(index)
}

/// All that code reads from tables.
pub(crate) type Uses = BTreeSet<Use>;

/// Tables, and what is read from tables.
#[derive(Default)]
pub(crate) struct Tables {
    pub(crate) list: Vec<C>,
    pub(crate) uses: Uses,
    /// What the parts and constants of these point to besides tables and statics, by its symbol.
    values: RefCell<BTreeMap<String, String>>,
}

impl Tables {
    pub(crate) fn new(list: &[C], uses: &Uses) -> Self {
        Tables {
            list: list.to_vec(),
            uses: uses.clone(),
            values: RefCell::default(),
        }
    }
}

/// Where a witness's constant is.
pub(crate) enum ConstantAt {
    Static(ItemId),
    /// It is this number, which is one of the impl's generic arguments.
    Number(u64),
}

impl Unit<'_> {
    /// The address of a witness's table.
    pub(crate) fn table(&self, witness: C) -> Known<String> {
        let found = self.types.impl_of(witness)?;
        let below = found.constants.len() + 1 + found.parts.len();
        Ok(offset(&self.table_symbol(witness), below as u64 * 8))
    }

    /// The trait whose tables this witness's is one of when code looks for a table among them. A witness that
    /// still lacks arguments has none of what the trait declares, so nothing opens it.
    fn opened_trait(&self, witness: C) -> Option<ItemId> {
        let is_whole = self.types.is_whole(witness) == Ok(true);
        let found = self.types.impl_of(witness).ok()?;
        is_whole.then_some(found.trait_id)
    }

    /// Every table of this trait that this thread knows, in the order of their numbers.
    pub(crate) fn tables_of(&self, trait_id: ItemId) -> Vec<C> {
        let is_of = |witness: &C| self.opened_trait(*witness) == Some(trait_id);
        self.tables.list.iter().copied().filter(is_of).collect()
    }

    /// The number of each table among those of its trait, if these are all tables. They count up from 0 with no
    /// gap, so that LLVM makes one jump of the choice between them, however many there are.
    pub(crate) fn numbers_of(&self, tables: &[C]) -> HashMap<C, u64> {
        let mut counts: HashMap<ItemId, u64> = HashMap::new();
        let number = |witness: &C| {
            let count = counts.entry(self.opened_trait(*witness)?).or_default();
            *count += 1;
            Some((*witness, *count - 1))
        };
        tables.iter().filter_map(number).collect()
    }

    /// Makes what these tables need for all that is read from them, which may be more tables.
    pub(crate) fn fill_tables(&self) {
        for witness in &self.tables.list {
            self.table_entries(*witness);
        }
    }

    /// A table's constants, the last of them first, and then its parts in that order and its methods. The number
    /// goes after the constants.
    fn table_entries(&self, witness: C) -> (Vec<String>, Vec<String>) {
        let found = match self.types.impl_of(witness) {
            Ok(found) => found,
            Err(lack) => {
                self.refuse(&self.types.name(witness), &self.reason(lack));
                return (Vec::new(), Vec::new());
            }
        };
        // One that still lacks arguments has no parts or methods, and nothing reads any from it.
        let is_whole = self.types.is_whole(witness) == Ok(true);
        let entry = |using: Use, make: &dyn Fn() -> Known<String>, otherwise: &str| {
            if !is_whole || !self.tables.uses.contains(&using) {
                return "null".to_string();
            }
            make().unwrap_or_else(|lack| {
                if let Lack::Misfit(why) | Lack::OtherType(why) | Lack::Refused(why) = lack {
                    self.refuse(&self.types.name(witness), &why);
                }
                otherwise.to_string()
            })
        };
        let (own, count) = (found.trait_id, |length: usize| 0..length as u32);
        let constant = |index: u32| {
            let make = || self.constant_entry(witness, own, index);
            entry(Use::Constant(own, index), &make, "null")
        };
        let part = |index: u32| {
            entry(
                Use::Part(index),
                &|| self.part_entry(witness, index),
                "null",
            )
        };
        let method = |index: u32| {
            let make = || self.method_entry(witness, own, index);
            entry(Use::Method(own, index), &make, TOO_DEEP)
        };
        let constants = count(found.constants.len()).rev().map(constant).collect();
        let parts = count(found.parts.len()).rev().map(part);
        let mut rest: Vec<String> = parts
            .chain(count(found.methods.len()).map(method))
            .collect();
        // The address has to be this table's own, even if it has no methods.
        if found.methods.is_empty() {
            rest.push("null".into());
        }
        (constants, rest)
    }

    /// The address of a value that nothing else has.
    fn value_entry(&self, symbol: String, value: String) -> String {
        self.tables
            .values
            .borrow_mut()
            .insert(symbol.clone(), value);
        symbol
    }

    fn constant_entry(&self, witness: C, trait_id: ItemId, index: u32) -> Known<String> {
        match self.constant_of(witness, trait_id, index)? {
            ConstantAt::Static(id) => self.static_pointer(id),
            ConstantAt::Number(n) => {
                Ok(self.value_entry(self.number_symbol(n), format!("i64 {n}")))
            }
        }
    }

    fn part_entry(&self, witness: C, index: u32) -> Known<String> {
        let part = self.types.part(witness, index)?;
        match self.types.node(part) {
            Node::Witness(..) => self.table(part),
            // Only parts of other traits with the same position are read, since a number has no table.
            Node::Const(_) => Ok("null".into()),
            _ => {
                let layout = self.types.layout(part)?;
                let value = format!("[2 x i64] [i64 {}, i64 {}]", layout.size, layout.align);
                Ok(self.value_entry(self.layout_symbol(layout), value))
            }
        }
    }

    fn method_entry(&self, witness: C, trait_id: ItemId, index: u32) -> Known<String> {
        let (id, args) = self.types.method(witness, trait_id, index, &[])?;
        let function = self
            .types
            .program
            .functions
            .get(&id)
            .and_then(|it| it.function.as_ref());
        // A method with generic parameters of its own isn't read from a table. Code that calls one looks for
        // the table among all of the trait's.
        if function.is_some_and(|it| it.generics.parameter_count as usize != args.len()) {
            return Ok("null".into());
        }
        Ok(self.function(id, args)?.to_string())
    }

    /// Defines the tables that this thread knows, with these numbers, and what they point to.
    pub(crate) fn define_tables(
        &self,
        numbers: &HashMap<C, u64>,
        mut define: impl FnMut(String, &str),
    ) {
        for witness in &self.tables.list {
            let symbol = self.table_symbol(*witness);
            let (constants, rest) = self.table_entries(*witness);
            let is_read = |own: ItemId| self.tables.uses.contains(&Use::Number(own));
            let number = match self.opened_trait(*witness) {
                Some(own) if is_read(own) => numbers[witness],
                _ => 0,
            };
            let list = |entries: &[String]| {
                let list: Vec<String> = entries.iter().map(|it| format!("ptr {it}")).collect();
                list.join(", ")
            };
            let [first, last] = [&constants, &rest].map(|it| format!("[{} x ptr]", it.len()));
            let ty = format!("{{ {first}, i64, {last} }}");
            self.declare(
                symbol.as_str(),
                format!("{symbol} = external hidden constant {ty}, align 8"),
            );
            let text = format!(
                "{symbol} = hidden constant {ty} {{ {first} [{}], i64 {number}, {last} [{}] }}, align 8\n",
                list(&constants),
                list(&rest)
            );
            define(symbol, &text);
        }
        for (symbol, value) in self.tables.values.borrow().iter() {
            define(
                symbol.clone(),
                &format!("{symbol} = private constant {value}\n"),
            );
        }
        // Its callers pass it what the method would take, which it ignores.
        let attributes = self.function_attributes();
        let text = format!(
            "define hidden void {TOO_DEEP}() {attributes} {{\n  call void @rattle_abort(i32 3)\n  unreachable\n}}\n"
        );
        self.declare(
            TOO_DEEP,
            format!("declare hidden void {TOO_DEEP}() nounwind"),
        );
        self.declare_abort();
        define(TOO_DEEP.into(), &text);
    }

    /// Where a witness's constant is: in a static, or in the witness itself.
    pub(crate) fn constant_of(
        &self,
        witness: C,
        trait_id: ItemId,
        index: u32,
    ) -> Known<ConstantAt> {
        let (found, (_, args)) = (
            self.types.impl_of(witness)?,
            self.types.as_witness(witness)?,
        );
        let constant = found
            .constants
            .get(index as usize)
            .filter(|_| found.trait_id == trait_id);
        let argument = |parameter: u32| match args.get(parameter as usize) {
            Some(argument) => Ok(*argument),
            None => refused(format!(
                "`{}` has no argument {parameter}",
                self.types.name(witness)
            )),
        };
        match constant {
            Some(ImplConstant::InStatic(id)) => Ok(ConstantAt::Static(*id)),
            Some(ImplConstant::Forwarded(parameter, own, which)) => {
                self.constant_of(argument(*parameter)?, *own, *which)
            }
            Some(ImplConstant::ConstParameter(parameter)) => Ok(ConstantAt::Number(
                self.types.as_const(argument(*parameter)?)?,
            )),
            None => {
                let trait_name = self.types.program.name(trait_id);
                misfit(format!(
                    "`{}` has no constant {index} of `{trait_name}`",
                    self.types.name(witness)
                ))
            }
        }
    }
}
