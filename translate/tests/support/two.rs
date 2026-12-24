//! A program of two crates, each with several modules. The numbers in some of its functions can be changed.

use super::bodies::{Crate, Impl};
use super::build::{Builder, crate_with_harness};
use super::encode::{
    Code, WRAPPING, binary, constant, copy, from_table, function, id, impl_constant, initial,
    known, method, place, rvalue, statement, table_part, term, ty,
};

/// How many plain functions each crate has besides the others.
pub const PLAIN: u64 = 300;

/// How many copies there are of the generic function.
const COPIES: u64 = 12;

/// The numbers that its functions have. The harness is told their sum.
#[derive(Clone)]
pub struct Numbers {
    /// One of the many plain functions of the library.
    pub plain: u64,
    /// An inline function of the library, which both crates use.
    pub inline: u64,
    /// Another, which only the first calls.
    pub inner: u64,
    /// A generic function of the library, which the program uses with several types.
    pub generic: u64,
    /// An inline method, which only a table has.
    pub method: u64,
    /// The initial value of a static of the library.
    pub initial: u64,
}

impl Default for Numbers {
    fn default() -> Self {
        Numbers {
            plain: 10,
            inline: 200,
            inner: 3000,
            generic: 40_000,
            method: 500_000,
            initial: 6_000_000,
        }
    }
}

/// What the program tells the harness.
pub fn expected(numbers: &Numbers) -> String {
    let Numbers {
        plain,
        inline,
        inner,
        generic,
        method,
        initial,
    } = numbers;
    // The library and the program both take the address of the inline function.
    let sum = plain + inline + inner + generic + method + initial;
    format!(" {sum} 1")
}

fn u64_of(number: u64) -> Code {
    constant(ty::u64(), number)
}

fn add(it: &mut Builder, a: Code, b: Code) -> Code {
    let sum = rvalue::binary(binary::add(WRAPPING), ty::u64(), a, b);
    it.set(ty::u64(), sum)
}

/// The crate `library`.
pub fn library(numbers: &Numbers) -> Crate {
    let mut own = Crate::new("library");
    let number = |number: u64, is_inline: bool| {
        let mut it = Builder::new(&[], ty::u64());
        it.function.hints[0] = is_inline;
        let value = it.set(ty::u64(), rvalue::operand(u64_of(number)));
        it.give(value)
    };
    own.function("plain", number(numbers.plain, false));
    for other in 0..PLAIN {
        own.function(&format!("plain{other}"), number(other, false));
    }
    let inner = own.function("inner", number(numbers.inner, true));

    let mut it = Builder::new(&[], ty::u64());
    it.function.hints[0] = true;
    let inner = it.call(ty::u64(), function(inner, &[]), &[]);
    let sum = add(&mut it, inner, u64_of(numbers.inline));
    let inline = own.function("inline", it.give(sum));

    let mut it = Builder::new(&[], ty::u64());
    it.function.generics = 1;
    it.set(ty::u64(), rvalue::size_of(ty::term(0)));
    let value = it.set(ty::u64(), rvalue::operand(u64_of(numbers.generic)));
    own.function("generic", it.give(value));

    own.statics(
        "POINTER",
        &[],
        ty::raw(),
        initial::function(inline, &[]),
        false,
    );
    let initial = initial::scalar(ty::u64(), u128::from(numbers.initial));
    own.statics("NUMBER", &[], ty::u64(), initial, false);
    own.thread_local("LOCAL", &[], ty::u64());

    // A trait whose method and part are read from tables, and a constant that isn't.
    let shape = own.id("Shape");
    for name in ["circle", "square", "triangle"] {
        let of_shape = own.function(&format!("{name}_method"), number(numbers.method, true));
        let it = Impl {
            trait_id: shape,
            terms: vec![term::of(ty::u32())],
            parts: vec![0],
            constants: vec![impl_constant::in_static(id("library::NUMBER"))],
            methods: vec![(of_shape, vec![])],
            ..Impl::default()
        };
        own.implement(name, it);
    }

    // It looks for the table among all of the trait's.
    let mut it = Builder::new(&[ty::non_null()], ty::u64());
    it.function.hints[0] = true;
    let constant = it.variable(ty::u64());
    let read = statement::read_constant(constant, known(0), shape, 0);
    it.add(statement::with_witness(copy(0), shape, &[], &[], &[read]));
    own.function("open", it.give(copy(constant)));
    own
}

/// The crate `program`, whose `main` uses all of the other.
pub fn program() -> Crate {
    let mut own = crate_with_harness("program");
    let shape = id("library::Shape");
    let mut users = Vec::new();
    for number in 0..PLAIN {
        let mut it = Builder::new(&[], ty::u64());
        // Besides `main`, one uses what is inline. In the library only the static does.
        let used = if number == 0 {
            "library::inline".to_string()
        } else {
            format!("library::plain{number}")
        };
        let value = it.call(ty::u64(), function(id(&used), &[]), &[]);
        users.push(own.function(&format!("user{number}"), it.give(value)));
    }

    let mut it = Builder::new(&[], ty::u8());
    for user in users {
        it.call(ty::u64(), function(user, &[]), &[]);
    }
    let mut sum = u64_of(0);
    for name in ["library::plain", "library::inline"] {
        let value = it.call(ty::u64(), function(id(name), &[]), &[]);
        sum = add(&mut it, sum, value);
    }
    let mut generic = sum.clone();
    for length in 0..COPIES {
        let term = it.term(term::array(ty::u16(), length));
        let named = function(id("library::generic"), &[known(term)]);
        generic = it.call(ty::u64(), named, &[]);
    }
    sum = add(&mut it, sum, generic);
    let mut found = [sum.clone(), sum.clone()];
    for name in ["triangle", "circle", "square"] {
        let witness = it.term(term::witness(id(&format!("library::{name}")), &[]));
        let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
        let of_table = method(from_table(table.clone()), shape, 0, &[]);
        found[0] = it.call(ty::u64(), of_table, &[]);
        it.set(ty::u64(), rvalue::size_from(table_part(table.clone(), 0)));
        found[1] = it.call(ty::u64(), function(id("library::open"), &[]), &[table]);
    }
    for value in found {
        sum = add(&mut it, sum, value);
    }
    it.set(
        ty::raw(),
        rvalue::thread_local_pointer(id("library::LOCAL")),
    );
    it.report(sum);

    let own_pointer = rvalue::function_pointer(function(id("library::inline"), &[]));
    let own_pointer = it.set(ty::raw(), own_pointer);
    let at = it.set(ty::raw(), rvalue::static_pointer(id("library::POINTER")));
    let other = it.set(ty::raw(), rvalue::load(place(at, ty::raw(), &[])));
    let is_same = rvalue::binary(binary::equal(), ty::raw(), own_pointer, other);
    let is_same = it.set(ty::boolean(), is_same);
    it.report_as(ty::boolean(), is_same);
    own.function("main", it.done());
    own
}
