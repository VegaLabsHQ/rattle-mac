//! Writes the bodies of functions, a statement at a time.

use super::bodies::{Crate, Function};
use super::encode::{Code, constant, copy, function, rvalue, statement, ty};

/// A function that is being written. It takes no generic arguments.
#[derive(Default)]
pub struct Builder {
    pub function: Function,
}

impl Builder {
    /// One that takes these, which are its first locals, and gives this.
    pub fn new(parameters: &[Code], result: Code) -> Self {
        let parameters = parameters.to_vec();
        Builder {
            function: Function {
                parameters,
                result,
                ..Function::default()
            },
        }
    }

    /// Adds a term, and gives its number.
    pub fn term(&mut self, term: Code) -> u32 {
        self.function.terms.push(term);
        self.function.generics + self.function.terms.len() as u32 - 1
    }

    /// Adds a term that is a type, and gives that type.
    pub fn ty(&mut self, term: Code) -> Code {
        ty::term(self.term(term))
    }

    /// Adds a variable.
    pub fn variable(&mut self, ty: Code) -> u32 {
        self.function.variables.push(ty);
        (self.function.parameters.len() + self.function.variables.len()) as u32 - 1
    }

    /// Adds a statement.
    pub fn add(&mut self, statement: Code) -> &mut Self {
        self.function.body.push(statement);
        self
    }

    /// Computes something of this type, and gives an operand that is it.
    pub fn set(&mut self, ty: Code, value: Code) -> Code {
        let local = self.variable(ty);
        self.add(statement::assign(local, value));
        copy(local)
    }

    /// Does the same with vectors.
    pub fn set_vector(&mut self, ty: Code, operation: Code) -> Code {
        let local = self.variable(ty);
        self.add(statement::vector(local, operation));
        copy(local)
    }

    /// Calls something, and gives an operand that is the result.
    pub fn call(&mut self, ty: Code, callee: Code, operands: &[Code]) -> Code {
        let local = self.variable(ty);
        self.add(statement::call(local, callee, operands));
        copy(local)
    }

    /// Tells the harness a `u64`.
    pub fn report(&mut self, value: Code) -> &mut Self {
        self.call(
            ty::unit(),
            function(super::encode::import("report"), &[]),
            &[value],
        );
        self
    }

    /// Tells the harness an integer of another type, with its sign.
    pub fn report_as(&mut self, from: Code, value: Code) -> &mut Self {
        let value = self.set(ty::u64(), rvalue::cast(from, ty::u64(), value));
        self.report(value)
    }

    /// The function, which gives this in the end.
    pub fn give(mut self, value: Code) -> Function {
        self.add(statement::give(value));
        self.function
    }

    /// The function, which gives the exit code 0 in the end.
    pub fn done(self) -> Function {
        self.give(constant(ty::u8(), 0))
    }
}

/// A `main` that runs whichever function of its crate the harness chooses, by its place among these.
pub fn choosing(cases: &[u64]) -> Function {
    let mut main = Builder::new(&[], ty::u8());
    let chosen = main.call(
        ty::u64(),
        function(super::encode::import("chosen"), &[]),
        &[],
    );
    let result = main.variable(ty::u8());
    let arm = |(number, case): (usize, &u64)| {
        let call = statement::call(result, function(*case, &[]), &[]);
        (
            vec![number as u128],
            vec![call, statement::give(copy(result))],
        )
    };
    let arms: Vec<_> = cases.iter().enumerate().map(arm).collect();
    main.add(statement::switch(
        chosen,
        &arms,
        &[statement::unreachable()],
    ));
    main.function
}

/// A crate that can use what the harness has.
pub fn crate_with_harness(name: &str) -> Crate {
    let mut out = Crate::new(name);
    out.import("chosen", &[], ty::u64());
    out.import("report", &[ty::u64()], ty::unit());
    out.import("now", &[], ty::u64());
    out.import("first_byte", &[ty::raw()], ty::u64());
    out
}
