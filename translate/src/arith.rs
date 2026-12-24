// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! Operators and casts, on scalars or on every lane of a vector at once.
//!
//! What each computes is in `logic/semantics/language/src/Operators.antt`. A `strict` operator is
//! undefined where it has no result, so it needs no test here.

use crate::body::{Fun, head};
use crate::mir::{BinaryOp, Format, IntTy, Mode, Rounding, Rvalue, Ty, UnaryOp, WideOp};
use crate::types::{Known, refused};

/// A scalar type, or a vector of that many.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct T {
    pub(crate) s: Ty,
    pub(crate) n: Option<u64>,
}

const I8: Ty = Ty::Int(IntTy::I8);
pub(crate) const U8: Ty = Ty::Int(IntTy::U8);
pub(crate) const U32: Ty = Ty::Int(IntTy::U32);
pub(crate) const U64: Ty = Ty::Int(IntTy::U64);

/// How LLVM writes a scalar's type.
pub(crate) fn ll(s: Ty) -> String {
    match s {
        Ty::Bool => "i8".into(),
        Ty::Int(i) => format!("i{}", i.width()),
        Ty::Usize | Ty::Isize => "i64".into(),
        Ty::RawPointer | Ty::NonNull => "ptr".into(),
        Ty::Float(Format::Binary32) | Ty::MaybeNan(Format::Binary32) => "float".into(),
        Ty::Float(Format::Binary64) | Ty::MaybeNan(Format::Binary64) => "double".into(),
        Ty::Unit | Ty::Term(_) => unreachable!("no value is held as {s:?}"),
    }
}

impl T {
    /// A scalar.
    pub(crate) fn one(s: Ty) -> T {
        T { s, n: None }
    }

    /// This type for each lane, or alone.
    pub(crate) fn wrap(self, element: &str) -> String {
        match self.n {
            None => element.into(),
            Some(n) => format!("<{n} x {element}>"),
        }
    }

    /// How LLVM writes it.
    pub(crate) fn ll(self) -> String {
        self.wrap(&ll(self.s))
    }

    fn bits(self, width: u32) -> String {
        self.wrap(&format!("i{width}"))
    }

    /// The end of an overloaded intrinsic's name.
    fn suffix_of(self, element: &str) -> String {
        let e = match element {
            "float" => "f32",
            "double" => "f64",
            e => e,
        };
        match self.n {
            None => e.into(),
            Some(n) => format!("v{n}{e}"),
        }
    }

    fn suffix(self) -> String {
        self.suffix_of(&ll(self.s))
    }

    /// A constant that each lane has.
    pub(crate) fn splat(self, value: impl std::fmt::Display, element: &str) -> String {
        match self.n {
            None => value.to_string(),
            Some(_) => format!("splat ({element} {value})"),
        }
    }

    /// An integer's width, and whether it is signed.
    pub(crate) fn int(self) -> Option<(u32, bool)> {
        match self.s {
            Ty::Int(i) => Some((i.width(), i.is_signed())),
            _ => None,
        }
    }

    fn is_float(self) -> bool {
        matches!(self.s, Ty::Float(_) | Ty::MaybeNan(_))
    }
}

/// The type of what arithmetic on these floats gives, which is `float_result` of the semantics. A NaN has no bits
/// in the result if it may have none in an operand, unless the mode chooses some.
pub(crate) fn float_result(mode: Mode, operands: &[Ty]) -> Known<Ty> {
    let (mut format, mut is_maybe_nan) = (None, false);
    for ty in operands {
        let (Ty::Float(own) | Ty::MaybeNan(own)) = *ty else {
            return refused(format!("a {ty:?} is given for a float"));
        };
        if format.is_some_and(|other| other != own) {
            return refused("it computes with floats of two formats");
        }
        format = Some(own);
        is_maybe_nan |= matches!(ty, Ty::MaybeNan(_));
    }
    let format = format.expect("arithmetic has operands");
    Ok(if is_maybe_nan && mode != Mode::AnyNan {
        Ty::MaybeNan(format)
    } else {
        Ty::Float(format)
    })
}

/// How LLVM writes a constant with these bits.
pub(crate) fn constant(s: Ty, bits: u128) -> String {
    match s {
        Ty::RawPointer | Ty::NonNull if bits == 0 => "null".into(),
        Ty::RawPointer | Ty::NonNull => format!("inttoptr (i64 {bits} to ptr)"),
        Ty::Float(f) | Ty::MaybeNan(f) => format!("bitcast (i{} {bits} to {})", f.width(), ll(s)),
        _ => bits.to_string(),
    }
}

impl Fun<'_, '_> {
    fn bool_of(&mut self, t: T, test: &str) -> String {
        self.ins(format_args!(
            "zext {} {test} to {}",
            t.wrap("i1"),
            t.wrap("i8")
        ))
    }

    /// An intrinsic whose operands and result all have type `t`, but for perhaps a constant at the end.
    fn same(&mut self, name: &str, t: T, operands: &[&str], last: Option<(&str, &str)>) -> String {
        let ty = t.ll();
        let mut arguments: Vec<(&str, &str)> = operands.iter().map(|it| (&*ty, *it)).collect();
        arguments.extend(last);
        self.intrinsic(&format!("llvm.{name}.{}", t.suffix()), &ty, &arguments)
    }

    /// A shift's amount, in the type of what is shifted.
    fn amount(&mut self, t: T, b: &str, from: Ty) -> Known<String> {
        let (Some((to, _)), Some((own, _))) = (t.int(), T::one(from).int()) else {
            return refused("it shifts something else than an integer, or by something else");
        };
        if own == to {
            return Ok(b.into());
        }
        let how = if own > to { "trunc" } else { "zext" };
        Ok(self.ins(format_args!("{how} {} {b} to {}", t.bits(own), t.bits(to))))
    }

    /// `b` has the same type as `a`, except for a shift or a rotation. Gives the scalar type of the result
    /// too.
    pub(crate) fn binary(
        &mut self,
        op: BinaryOp,
        t: T,
        a: &str,
        b: &str,
        b_type: Ty,
    ) -> Known<(String, Ty)> {
        use BinaryOp::{
            Add, Div, Eq, Ge, Gt, Le, Lt, Max, Maximum, Min, Minimum, Mul, Ne, Rem, Sub, ThreeWay,
        };
        let test = match op {
            Eq => "eq",
            Ne => "ne",
            Lt => "lt",
            Le => "le",
            Gt => "gt",
            Ge => "ge",
            _ if t.is_float() => {
                let ty = match op {
                    Add(mode) | Sub(mode) | Mul(mode) | Div(mode) | Rem(mode) | Min(mode)
                    | Max(mode) | Minimum(mode) | Maximum(mode) => {
                        float_result(mode, &[t.s, b_type])?
                    }
                    _ => t.s,
                };
                return Ok((self.float_binary(op, t, a, b)?, ty));
            }
            ThreeWay => return Ok((self.int_binary(op, t, a, b, b_type)?, I8)),
            _ => return Ok((self.int_binary(op, t, a, b, b_type)?, t.s)),
        };
        let is_equality = test == "eq" || test == "ne";
        let holds = if t.is_float() && !is_equality {
            self.float_order(&format!("o{test}"), t, a, b)
        } else {
            let how = if t.is_float() {
                format!("fcmp {}{test}", if test == "ne" { "u" } else { "o" })
            } else if is_equality {
                format!("icmp {test}")
            } else {
                let is_signed = t.int().is_some_and(|int| int.1);
                format!("icmp {}{test}", if is_signed { "s" } else { "u" })
            };
            self.ins(format_args!("{how} {} {a}, {b}", t.ll()))
        };
        Ok((self.bool_of(t, &holds), Ty::Bool))
    }

    /// The same floats, but LLVM sees no more than that they are some. This takes no instruction.
    fn hidden_float(&mut self, t: T, a: &str) -> String {
        self.same("arithmetic.fence", t, &[a], None)
    }

    /// Whether one float is less or greater than another. Apple's clang makes `fmaxnm` or `fminnm` of a comparison and a
    /// choice between what was compared, if one of the two is known to be no NaN. For a signaling NaN those give a NaN, and
    /// not the other. Any code can come to have this form once functions are inlined, so here LLVM never sees that what is
    /// compared is what is chosen from. LLVM 23 doesn't do it.
    fn float_order(&mut self, test: &str, t: T, a: &str, b: &str) -> String {
        // What is hidden stays in a loop if it changes there, and such a loop isn't vectorized. A constant doesn't change.
        let is_constant = |value: &str| !value.starts_with('%');
        let (a, b) = if is_constant(a) && !is_constant(b) {
            (self.hidden_float(t, a), b.to_string())
        } else {
            (a.to_string(), self.hidden_float(t, b))
        };
        self.ins(format_args!("fcmp {test} {} {a}, {b}", t.ll()))
    }

    /// Whether a float is a NaN. LLVM knows when a square root is one, and leaves out a choice between a constant NaN and
    /// such a root, though the root may have other bits. So it doesn't see here what the float is.
    fn float_is_nan(&mut self, t: T, a: &str) -> String {
        let hidden = self.hidden_float(t, a);
        self.ins(format_args!("fcmp uno {} {hidden}, {hidden}", t.ll()))
    }

    fn float_binary(&mut self, op: BinaryOp, t: T, a: &str, b: &str) -> Known<String> {
        use BinaryOp::{Add, CopySign, Div, Max, Maximum, Min, Minimum, Mul, Rem, Sub};
        let ty = t.ll();
        let plain = match op {
            Add(_) => "fadd",
            Sub(_) => "fsub",
            Mul(_) => "fmul",
            Div(_) => "fdiv",
            Rem(_) => "frem",
            // A NaN on the left gives the right, and of equals the first wins.
            Min(_) | Max(_) => {
                let how = if matches!(op, Min(_)) { "olt" } else { "ogt" };
                let better = self.float_order(how, t, b, a);
                let nan = self.ins(format_args!("fcmp uno {ty} {a}, {a}"));
                let i1 = t.wrap("i1");
                let takes_b = self.ins(format_args!("or {i1} {better}, {nan}"));
                return Ok(self.ins(format_args!("select {i1} {takes_b}, {ty} {b}, {ty} {a}")));
            }
            Minimum(_) => return Ok(self.same("minimum", t, &[a, b], None)),
            Maximum(_) => return Ok(self.same("maximum", t, &[a, b], None)),
            CopySign => return Ok(self.same("copysign", t, &[a, b], None)),
            _ => return self.meaningless(format_args!("{op:?} on a float")),
        };
        Ok(self.ins(format_args!("{plain} {ty} {a}, {b}")))
    }

    fn int_binary(&mut self, op: BinaryOp, t: T, a: &str, b: &str, b_type: Ty) -> Known<String> {
        use BinaryOp::{
            Add, BitAnd, BitDeposit, BitExtract, BitNand, BitOr, BitXor, CarrylessMul, Div, Max,
            Min, Mul, Rem, RotateLeft, RotateRight, Shl, Shr, Sub, ThreeWay,
        };
        let ty = t.ll();
        let (width, signed) = match (t.int(), op) {
            (Some(int), _) => int,
            // Addresses compare as unsigned numbers.
            (None, ThreeWay) if matches!(t.s, Ty::RawPointer | Ty::NonNull) => (64, false),
            (None, BitAnd | BitOr | BitXor | BitNand) if t.s == Ty::Bool => (8, false),
            _ => return self.meaningless(format_args!("{op:?} on {:?}", t.s)),
        };
        let element = ll(t.s);
        let s = if signed { "s" } else { "u" };
        let plain = match op {
            BitAnd => "and",
            BitOr => "or",
            BitXor => "xor",
            BitNand => {
                let both = self.ins(format_args!("and {ty} {a}, {b}"));
                let ones = if t.s == Ty::Bool { "1" } else { "-1" };
                return Ok(self.ins(format_args!("xor {ty} {both}, {}", t.splat(ones, &element))));
            }
            Add(Mode::Saturating) => {
                return Ok(self.same(&format!("{s}add.sat"), t, &[a, b], None));
            }
            Sub(Mode::Saturating) => {
                return Ok(self.same(&format!("{s}sub.sat"), t, &[a, b], None));
            }
            Mul(Mode::Saturating) => {
                return Ok(self.same(&format!("{s}mul.fix.sat"), t, &[a, b], Some(("i32", "0"))));
            }
            Add(_) => "add",
            Sub(_) => "sub",
            Mul(_) => "mul",
            Div(mode) | Rem(mode) if signed && mode != Mode::Strict => {
                // LLVM's division is undefined at `MIN / -1`.
                let i1 = t.wrap("i1");
                let is_minus_one =
                    self.ins(format_args!("icmp eq {ty} {b}, {}", t.splat(-1, &element)));
                let one = t.splat(1, &element);
                let safe = self.ins(format_args!(
                    "select {i1} {is_minus_one}, {ty} {one}, {ty} {b}"
                ));
                let zero = t.splat(0, &element);
                let (how, other) = match op {
                    Div(Mode::Saturating) => ("sdiv", self.same("ssub.sat", t, &[&zero, a], None)),
                    Div(_) => ("sdiv", self.ins(format_args!("sub {ty} {zero}, {a}"))),
                    _ => ("srem", zero),
                };
                let r = self.ins(format_args!("{how} {ty} {a}, {safe}"));
                return Ok(self.ins(format_args!(
                    "select {i1} {is_minus_one}, {ty} {other}, {ty} {r}"
                )));
            }
            Div(_) if signed => "sdiv",
            Div(_) => "udiv",
            Rem(_) if signed => "srem",
            Rem(_) => "urem",
            Min(_) => return Ok(self.same(&format!("{s}min"), t, &[a, b], None)),
            Max(_) => return Ok(self.same(&format!("{s}max"), t, &[a, b], None)),
            Shl(mode) | Shr(mode) => {
                let mut b = self.amount(t, b, b_type)?;
                if mode != Mode::Strict {
                    b = self.ins(format_args!(
                        "and {ty} {b}, {}",
                        t.splat(width - 1, &element)
                    ));
                }
                let how = match op {
                    Shl(_) => "shl",
                    _ if signed => "ashr",
                    _ => "lshr",
                };
                return Ok(self.ins(format_args!("{how} {ty} {a}, {b}")));
            }
            RotateLeft | RotateRight => {
                let b = self.amount(t, b, b_type)?;
                let how = if op == RotateLeft { "fshl" } else { "fshr" };
                return Ok(self.same(how, t, &[a, a, &b], None));
            }
            ThreeWay => {
                let more = self.ins(format_args!("icmp {s}gt {ty} {a}, {b}"));
                let less = self.ins(format_args!("icmp {s}lt {ty} {a}, {b}"));
                let (more, less) = (self.bool_of(t, &more), self.bool_of(t, &less));
                return Ok(self.ins(format_args!("sub {} {more}, {less}", t.wrap("i8"))));
            }
            BitDeposit => return self.deposit(t, width, a, b),
            BitExtract => return self.extract(t, width, a, b),
            CarrylessMul => return self.carryless_product(t, width, width, a, b),
            _ => return self.meaningless(format_args!("{op:?} on an integer")),
        };
        Ok(self.ins(format_args!("{plain} {ty} {a}, {b}")))
    }

    /// Runs a step for each of the lowest `count` bits of an integer, from the lowest up, and gives what the
    /// last step makes of these integers, which all have this width. A step gets a number with just the bit
    /// that it is for, and what the one before it made.
    ///
    /// Of a vector, a step is for every lane at once.
    fn for_each_bit<const N: usize>(
        &mut self,
        t: T,
        width: u32,
        count: u32,
        start: [&str; N],
        step: impl FnOnce(&mut Self, &str, &[String; N]) -> [String; N],
    ) -> Known<[String; N]> {
        let (ty, one) = (t.bits(width), t.splat(1, &format!("i{width}")));
        let size = u64::from(width) / 8 * t.n.unwrap_or(1);
        let held = |me: &mut Self, value: &str| {
            let at = me.scratch(size, 16);
            me.line(format_args!("store {ty} {value}, ptr {at}, align 16"));
            at
        };
        let load =
            |me: &mut Self, at: &String| me.ins(format_args!("load {ty}, ptr {at}, align 16"));
        let own = held(self, &one);
        let all = start.map(|value| held(self, value));
        self.for_each_below(u64::from(count), |me, _| {
            let bit = load(me, &own);
            let old = all.each_ref().map(|at| load(me, at));
            let new = step(me, &bit, &old);
            let next = me.ins(format_args!("shl {ty} {bit}, {one}"));
            for (at, value) in all.iter().zip(&new).chain([(&own, &next)]) {
                me.line(format_args!("store {ty} {value}, ptr {at}, align 16"));
            }
            Ok(())
        })?;
        Ok(all.map(|at| load(self, &at)))
    }

    /// `yes` where these integers have a bit in common, and `no` where they have none.
    fn if_common(&mut self, t: T, width: u32, (a, b): (&str, &str), yes: &str, no: &str) -> String {
        let (ty, zero) = (t.bits(width), t.splat(0, &format!("i{width}")));
        let common = self.ins(format_args!("and {ty} {a}, {b}"));
        let has_some = self.ins(format_args!("icmp ne {ty} {common}, {zero}"));
        let i1 = t.wrap("i1");
        self.ins(format_args!(
            "select {i1} {has_some}, {ty} {yes}, {ty} {no}"
        ))
    }

    /// The low bits, spread over the places where the mask is set.
    fn deposit(&mut self, t: T, width: u32, bits: &str, mask: &str) -> Known<String> {
        let (ty, element) = (t.bits(width), format!("i{width}"));
        let (zero, one) = (t.splat(0, &element), t.splat(1, &element));
        let start = [zero.as_str(), bits];
        let [all, _] = self.for_each_bit(t, width, width, start, |me, bit, [all, left]| {
            // The lowest bit that is left goes here if the mask has this place, and then it is used up.
            let here = me.if_common(t, width, (left, &one), bit, &zero);
            let here = me.ins(format_args!("and {ty} {here}, {mask}"));
            let rest = me.ins(format_args!("lshr {ty} {left}, {one}"));
            [
                me.ins(format_args!("or {ty} {all}, {here}")),
                me.if_common(t, width, (mask, bit), &rest, left),
            ]
        })?;
        Ok(all)
    }

    /// The bits where the mask is set, packed into the low places.
    fn extract(&mut self, t: T, width: u32, bits: &str, mask: &str) -> Known<String> {
        let (ty, element) = (t.bits(width), format!("i{width}"));
        let (zero, one) = (t.splat(0, &element), t.splat(1, &element));
        let wanted = self.ins(format_args!("and {ty} {bits}, {mask}"));
        let start = [zero.as_str(), &one];
        let [all, _] = self.for_each_bit(t, width, width, start, |me, bit, [all, to]| {
            // What is in this place goes to the next one that is free.
            let there = me.if_common(t, width, (&wanted, bit), to, &zero);
            let next = me.ins(format_args!("shl {ty} {to}, {one}"));
            [
                me.ins(format_args!("or {ty} {all}, {there}")),
                me.if_common(t, width, (mask, bit), &next, to),
            ]
        })?;
        Ok(all)
    }

    /// The low bits of a product whose additions are exclusive ors. Only the lowest `count` bits of `b` may be
    /// set.
    fn carryless_product(
        &mut self,
        t: T,
        width: u32,
        count: u32,
        a: &str,
        b: &str,
    ) -> Known<String> {
        let (ty, element) = (t.bits(width), format!("i{width}"));
        let (zero, one) = (t.splat(0, &element), t.splat(1, &element));
        let start = [zero.as_str(), a];
        let [all, _] = self.for_each_bit(t, width, count, start, |me, bit, [all, moved]| {
            let more = me.if_common(t, width, (b, bit), moved, &zero);
            [
                me.ins(format_args!("xor {ty} {all}, {more}")),
                me.ins(format_args!("shl {ty} {moved}, {one}")),
            ]
        })?;
        Ok(all)
    }

    /// Gives the scalar type of the result too.
    pub(crate) fn unary(&mut self, op: UnaryOp, t: T, a: &str) -> Known<(String, Ty)> {
        let ty = t.ll();
        if t.is_float() {
            return self.float_unary(op, t, a);
        }
        let element = ll(t.s);
        let r = match op {
            UnaryOp::Not if t.s == Ty::Bool => {
                self.ins(format_args!("xor {ty} {a}, {}", t.splat(1, "i8")))
            }
            _ if t.int().is_none() => return self.meaningless(format_args!("{op:?} on {:?}", t.s)),
            UnaryOp::Neg => self.ins(format_args!("sub {ty} {}, {a}", t.splat(0, &element))),
            UnaryOp::Not => self.ins(format_args!("xor {ty} {a}, {}", t.splat(-1, &element))),
            UnaryOp::Abs(Mode::Saturating) => {
                let zero = t.splat(0, &element);
                let negated = self.same("ssub.sat", t, &[&zero, a], None);
                self.same("smax", t, &[a, &negated], None)
            }
            UnaryOp::Abs(_) => self.same("abs", t, &[a], Some(("i1", "false"))),
            UnaryOp::LeadingZeros => self.same("ctlz", t, &[a], Some(("i1", "false"))),
            UnaryOp::TrailingZeros => self.same("cttz", t, &[a], Some(("i1", "false"))),
            UnaryOp::CountOnes => self.same("ctpop", t, &[a], None),
            UnaryOp::SwapBytes if element == "i8" => a.into(),
            UnaryOp::SwapBytes => self.same("bswap", t, &[a], None),
            UnaryOp::ReverseBits => self.same("bitreverse", t, &[a], None),
            _ => return self.meaningless(format_args!("{op:?} on an integer")),
        };
        Ok((r, t.s))
    }

    fn float_unary(&mut self, op: UnaryOp, t: T, a: &str) -> Known<(String, Ty)> {
        let ty = t.ll();
        let r = match op {
            UnaryOp::Neg => self.ins(format_args!("fneg {ty} {a}")),
            UnaryOp::Abs(_) => self.same("fabs", t, &[a], None),
            UnaryOp::Sqrt(_) => self.same("sqrt", t, &[a], None),
            UnaryOp::ToWhole(_, way) => {
                let name = match way {
                    Rounding::TowardZero => "trunc",
                    Rounding::TowardNegative => "floor",
                    Rounding::TowardPositive => "ceil",
                    Rounding::TiesAway => "round",
                    Rounding::TiesEven => "roundeven",
                };
                self.same(name, t, &[a], None)
            }
            UnaryOp::IsNan => {
                let is_nan = self.float_is_nan(t, a);
                return Ok((self.bool_of(t, &is_nan), Ty::Bool));
            }
            UnaryOp::Canonical => {
                let nan = self.float_is_nan(t, a);
                let element = ll(t.s);
                let bits = if element == "float" {
                    0x7fc0_0000
                } else {
                    0x7ff8_0000_0000_0000
                };
                let fixed = t.splat(constant(t.s, bits), &element);
                let i1 = t.wrap("i1");
                self.ins(format_args!("select {i1} {nan}, {ty} {fixed}, {ty} {a}"))
            }
            _ => return self.meaningless(format_args!("{op:?} on a float")),
        };
        let ty = match (op, t.s) {
            (UnaryOp::Sqrt(mode) | UnaryOp::ToWhole(mode, _), _) => float_result(mode, &[t.s])?,
            (UnaryOp::Canonical, Ty::MaybeNan(format)) => Ty::Float(format),
            _ => t.s,
        };
        Ok((r, ty))
    }

    /// The type that a cast goes to has as many lanes as `from`.
    pub(crate) fn cast(&mut self, rvalue: &Rvalue, from: T, to: Ty, a: &str) -> Known<String> {
        let to = T { s: to, n: from.n };
        let (f, r) = (from.ll(), to.ll());
        let is_saturating = matches!(rvalue, Rvalue::SaturatingCast(..));
        if f == r && !is_saturating {
            return Ok(a.into());
        }
        let meaning = format_args!("{} from {:?} to {:?}", head(rvalue), from.s, to.s);
        if matches!(rvalue, Rvalue::BitCast(..)) {
            // It goes from a float to an integer with as many bits, or back.
            let width_of = |t: T| match t.s {
                Ty::Int(int) => Some(int.width()),
                Ty::Float(format) | Ty::MaybeNan(format) => Some(format.width()),
                _ => None,
            };
            if width_of(from).is_none() || width_of(from) != width_of(to) {
                return self.meaningless(meaning);
            }
            return Ok(self.ins(format_args!("bitcast {f} {a} to {r}")));
        }
        let from_int = from.int().or((from.s == Ty::Bool).then_some((8, false)));
        let how = match (from.is_float(), from_int, to.is_float(), to.int()) {
            (true, _, true, _) if f == r => return Ok(a.into()),
            (true, _, true, _) if ll(from.s) == "float" => "fpext",
            (true, _, true, _) => "fptrunc",
            (_, Some((_, true)), true, _) => "sitofp",
            (_, Some((_, false)), true, _) => "uitofp",
            (true, _, _, Some((_, signed))) => {
                let how = if signed { "fptosi" } else { "fptoui" };
                if is_saturating {
                    let name = format!("llvm.{how}.sat.{}.{}", to.suffix(), from.suffix());
                    return Ok(self.intrinsic(&name, &r, &[(&f, a)]));
                }
                how
            }
            (_, Some(own), _, Some(target)) => {
                if is_saturating {
                    return Ok(self.clamp(from, own, target, a));
                }
                match own {
                    (width, _) if target.0 < width => "trunc",
                    (_, true) => "sext",
                    (_, false) => "zext",
                }
            }
            _ => return self.meaningless(meaning),
        };
        Ok(self.ins(format_args!("{how} {f} {a} to {r}")))
    }

    fn clamp(
        &mut self,
        t: T,
        (from, from_signed): (u32, bool),
        (to, to_signed): (u32, bool),
        a: &str,
    ) -> String {
        // Both ranges fit in this many bits, with a sign.
        let wide = from.max(to) * 2;
        let (w, element) = (t.bits(wide), format!("i{wide}"));
        let how = if from_signed { "sext" } else { "zext" };
        let a = self.ins(format_args!("{how} {} {a} to {w}", t.ll()));
        let most = if to_signed {
            (1u128 << (to - 1)) - 1
        } else {
            u128::MAX >> (128 - to)
        };
        let least = if to_signed {
            format!("-{}", 1u128 << (to - 1))
        } else {
            "0".into()
        };
        let suffix = t.suffix_of(&element);
        let (most, least) = (t.splat(most, &element), t.splat(least, &element));
        let a = self.intrinsic(&format!("llvm.smin.{suffix}"), &w, &[(&w, &a), (&w, &most)]);
        let a = self.intrinsic(
            &format!("llvm.smax.{suffix}"),
            &w,
            &[(&w, &a), (&w, &least)],
        );
        self.ins(format_args!("trunc {w} {a} to {}", t.bits(to)))
    }

    /// Multiplies and adds, and rounds once.
    pub(crate) fn mul_add(&mut self, t: T, a: &str, b: &str, c: &str) -> String {
        self.same("fma", t, &[a, b, c], None)
    }

    /// Shifts two numbers side by side, and gives the one that ends up in the place of the first or the last.
    pub(crate) fn funnel(
        &mut self,
        name: &str,
        t: T,
        high: &str,
        low: &str,
        amount: &str,
        amount_type: Ty,
    ) -> Known<String> {
        let amount = self.amount(t, amount, amount_type)?;
        Ok(self.same(name, t, &[high, low, &amount], None))
    }

    /// The low half of a number with twice this many bits, and then the high one.
    fn halves(&mut self, t: T, width: u32, both: &str) -> (String, String) {
        let (half, w) = (t.bits(width), t.bits(width * 2));
        let low = self.ins(format_args!("trunc {w} {both} to {half}"));
        let high = self.ins(format_args!("lshr {w} {both}, {width}"));
        (low, self.ins(format_args!("trunc {w} {high} to {half}")))
    }

    /// An operator with two results.
    pub(crate) fn wide(
        &mut self,
        op: WideOp,
        s: Ty,
        operands: &[String],
    ) -> Known<(String, String)> {
        let t = T::one(s);
        let (Some((width, signed)), [a, b, more @ ..]) = (t.int(), operands) else {
            return refused(format!("{op:?} lacks an operand, or one is no integer"));
        };
        let ty = t.ll();
        let how = match op {
            WideOp::OverflowingAdd => "add",
            WideOp::OverflowingSub => "sub",
            WideOp::OverflowingMul => "mul",
            WideOp::WideningMul => {
                let w = format!("i{}", width * 2);
                let how = if signed { "sext" } else { "zext" };
                let widened =
                    |me: &mut Self, it: &str| me.ins(format_args!("{how} {ty} {it} to {w}"));
                let (a, b) = (widened(self, a), widened(self, b));
                let mut r = self.ins(format_args!("mul {w} {a}, {b}"));
                for it in more {
                    let it = widened(self, it);
                    r = self.ins(format_args!("add {w} {r}, {it}"));
                }
                return Ok(self.halves(t, width, &r));
            }
            WideOp::WideningCarrylessMul => {
                let w = t.bits(width * 2);
                let [a, b] = [a, b].map(|it| self.ins(format_args!("zext {ty} {it} to {w}")));
                let product = self.carryless_product(t, width * 2, width, &a, &b)?;
                return Ok(self.halves(t, width, &product));
            }
        };
        let pair = format!("{{ {ty}, i1 }}");
        let name = format!(
            "llvm.{}{how}.with.overflow.{ty}",
            if signed { "s" } else { "u" }
        );
        let step = |me: &mut Self, a: &str, b: &str| {
            let r = me.intrinsic(&name, &pair, &[(&ty, a), (&ty, b)]);
            let value = me.ins(format_args!("extractvalue {pair} {r}, 0"));
            (value, me.ins(format_args!("extractvalue {pair} {r}, 1")))
        };
        let (mut r, mut over) = step(self, a, b);
        if let Some(carry) = more.first() {
            // The true result is out of range if just one step wrapped.
            let carry = if width > 8 {
                self.ins(format_args!("zext i8 {carry} to {ty}"))
            } else {
                carry.clone()
            };
            let (next, also) = step(self, &r, &carry);
            r = next;
            over = self.ins(format_args!("xor i1 {over}, {also}"));
        }
        Ok((r, self.ins(format_args!("zext i1 {over} to i8"))))
    }
}
