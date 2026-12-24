//! Operators and conditions, where what is known of the operands gives a shorter way to compute them.
//!
//! A sum or a difference that is checked for overflow has several statements, since MIR has no flags of the processor. In
//! the dialect of Rust, `compiler/elaborate/src/emit/arithmetic.rt` writes them:
//!
//! | Of | Statements |
//! |---|---|
//! | Signed `a + b` | `r = wrapping_add(a, b)`, `back = r < a`, `sign = b < 0`, `test = back != sign`, the check of `test` |
//! | Signed `a - b` | `r = wrapping_sub(a, b)`, `back = r > a`, and the same |
//! | Unsigned `a + b` | `room = !b`, `test = a > room`, the check of `test`, `r = a + b` |
//! | Unsigned `a - b` | `test = a < b`, the check of `test`, `r = a - b` |
//!
//! LLVM doesn't see that the test of a signed one is a flag that the operation itself sets, nor that the sum after an
//! unsigned test is the one that the test is about. So here `r` and `test` come from one `with.overflow` of LLVM. All other
//! statements still give their locals what they say, whatever else may read those. LLVM drops them if nothing does.
//!
//! An unsigned difference and an unsigned sum with a constant stay as they are. Their tests are comparisons that LLVM can
//! derive from others, by which it leaves out needless ones. It derives less from `with.overflow`: `README.md` has the numbers.

use crate::body::Fun;
use crate::mir::{BinaryOp, Body, Local, Mode, Operand, Rvalue, Statement, Ty, UnaryOp, WideOp};
use crate::types::Known;
use std::ptr;

/// A sum or a difference, of which a statement tests whether it overflows.
struct Tested<'a> {
    op: WideOp,
    is_signed: bool,
    operands: [&'a Operand; 2],
    result: Goal<'a>,
}

/// What gets the result of a sum or a difference.
enum Goal<'a> {
    /// This local, which has it before the test
    Local(Local),
    /// What this statement assigns to, which comes after the check
    Statement(&'a Statement),
}

/// A result that was computed before the statement that assigns it.
pub(crate) struct Early<'a> {
    by: &'a Statement,
    ty: Ty,
    value: String,
}

/// Whether each of these locals can be assigned without a change to another of them or to an operand.
fn are_apart(locals: &[Local], operands: [&Operand; 2]) -> bool {
    locals.iter().enumerate().all(|(index, local)| {
        !locals[..index].contains(local) && !operands.contains(&&Operand::Copy(*local))
    })
}

/// What the last of these statements tests, if they end with those of a signed sum or difference.
fn signed(statements: &[Statement]) -> Option<Tested<'_>> {
    let [
        ..,
        Statement::Assign(result, Rvalue::Binary(op, _, a, b)),
        Statement::Assign(back, Rvalue::Binary(way, _, Operand::Copy(end), start)),
        Statement::Assign(sign, Rvalue::Binary(BinaryOp::Lt, _, by, Operand::Constant(_, 0))),
        Statement::Assign(
            _,
            Rvalue::Binary(BinaryOp::Ne, _, Operand::Copy(left), Operand::Copy(right)),
        ),
    ] = statements
    else {
        return None;
    };
    let op = match (op, way) {
        (BinaryOp::Add(Mode::Wrapping), BinaryOp::Lt) => WideOp::OverflowingAdd,
        (BinaryOp::Sub(Mode::Wrapping), BinaryOp::Gt) => WideOp::OverflowingSub,
        _ => return None,
    };
    let is_test = (end, start, by, left, right) == (result, a, b, back, sign);
    (is_test && are_apart(&[*result, *back, *sign], [a, b])).then_some(Tested {
        op,
        is_signed: true,
        operands: [a, b],
        result: Goal::Local(*result),
    })
}

/// What the second of these statements tests, if they start with those of an unsigned sum.
fn unsigned(statements: &[Statement]) -> Option<Tested<'_>> {
    let [
        Statement::Assign(room, Rvalue::Unary(UnaryOp::Not, _, b @ Operand::Copy(_))),
        Statement::Assign(
            test,
            Rvalue::Binary(BinaryOp::Gt, _, a @ Operand::Copy(_), Operand::Copy(most)),
        ),
        Statement::Cond(Operand::Copy(tested), on_true, on_false),
        sum @ Statement::Assign(_, Rvalue::Binary(BinaryOp::Add(_), _, left, right)),
        ..,
    ] = statements
    else {
        return None;
    };
    // Then the sum only runs right after a test that was false. Without an overflow, it is the same in every mode.
    let is_check = on_false.is_empty()
        && matches!(
            on_true.last(),
            Some(
                Statement::Exit(_)
                    | Statement::Return(_)
                    | Statement::Abort(_)
                    | Statement::Unreachable
            )
        );
    let is_test = (most, tested, left, right) == (room, test, a, b);
    (is_check && is_test && are_apart(&[*room], [a, b])).then_some(Tested {
        op: WideOp::OverflowingAdd,
        is_signed: false,
        operands: [a, b],
        result: Goal::Statement(sum),
    })
}

impl<'a> Fun<'_, 'a> {
    /// Computes what a statement assigns together with what others next to it do, if that is shorter. Tells whether it did.
    pub(crate) fn assign_folded(&mut self, body: &'a Body, index: usize) -> Known<bool> {
        let statement = &body[index];
        let Statement::Assign(target, _) = statement else {
            return Ok(false);
        };
        let early = self.early.pop_if(|early| ptr::eq(early.by, statement));
        if let Some(Early { ty, value, .. }) = early {
            self.set_scalar(*target, ty, value)?;
            return Ok(true);
        }
        let found = signed(&body[..=index]);
        let found = found.or_else(|| unsigned(&body[index.checked_sub(1)?..]));
        let Some(tested) = found else {
            return Ok(false);
        };
        let [a, b] = tested.operands;
        let ((a, t), (b, u)) = (self.value(a)?, self.value(b)?);
        let is_signed = t.int().map(|(_, is_signed)| is_signed);
        if t != u || is_signed != Some(tested.is_signed) {
            return Ok(false);
        }
        let (value, test) = self.wide(tested.op, t.s, &[a, b])?;
        match tested.result {
            Goal::Local(local) => self.set_scalar(local, t.s, value)?,
            Goal::Statement(by) => self.early.push(Early { by, ty: t.s, value }),
        }
        self.set_scalar(*target, Ty::Bool, test)?;
        Ok(true)
    }

    /// A binary operator on two operands, or on this many lanes of them. Gives the scalar type of the result
    /// too.
    pub(crate) fn binary_operator(
        &mut self,
        op: BinaryOp,
        a: &Operand,
        b: &Operand,
        lanes: Option<u64>,
    ) -> Known<(String, Ty)> {
        let (a, t) = self.lanes_of(a, lanes)?;
        let (b, u) = self.lanes_of(b, lanes)?;
        self.binary(op, t, &a, &b, u.s)
    }

    /// Whether a `bool` is true, as an `i1`.
    pub(crate) fn condition(&mut self, test: &Operand) -> Known<String> {
        let (test, _) = self.value(test)?;
        Ok(self.ins(format!("trunc i8 {test} to i1")))
    }
}
