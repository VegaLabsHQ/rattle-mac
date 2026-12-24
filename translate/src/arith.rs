//! Operators and casts, on scalars or on every lane of a vector at once.
//!
//! What each computes is in `logic/semantics/language/src/Operators.antt`. A `strict` operator is
//! undefined where it has no result, so it needs no test here.

use crate::emit::Fun;
use crate::mir::*;

/// A scalar type, or a vector of that many.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct T { pub s: Ty, pub n: Option<u64> }

pub const I8: Ty = Ty::Int(IntTy::I8);
pub const U32: Ty = Ty::Int(IntTy::U32);
pub const U64: Ty = Ty::Int(IntTy::U64);

/// How LLVM writes a scalar's type.
pub fn ll(s: Ty) -> String {
    match s {
        Ty::Bool => "i8".into(),
        Ty::Int(i) => format!("i{}", i.width()),
        Ty::Usize | Ty::Isize => "i64".into(),
        Ty::RawPointer | Ty::NonNull => "ptr".into(),
        Ty::Float(Format::Binary32) | Ty::MaybeNan(Format::Binary32) => "float".into(),
        Ty::Float(Format::Binary64) | Ty::MaybeNan(Format::Binary64) => "double".into(),
        Ty::Unit | Ty::Term(_) => unreachable!("{s:?}"),
    }
}

impl T {
    pub fn one(s: Ty) -> T { T { s, n: None } }
    pub fn wrap(self, element: &str) -> String { match self.n { None => element.into(), Some(n) => format!("<{n} x {element}>") } }
    pub fn ll(self) -> String { self.wrap(&ll(self.s)) }
    fn bits(self, width: u32) -> String { self.wrap(&format!("i{width}")) }
    /// The end of an overloaded intrinsic's name.
    fn suffix_of(self, element: &str) -> String {
        let e = match element { "float" => "f32", "double" => "f64", e => e };
        match self.n { None => e.into(), Some(n) => format!("v{n}{e}") }
    }
    fn suffix(self) -> String { self.suffix_of(&ll(self.s)) }
    pub fn splat(self, value: impl std::fmt::Display, element: &str) -> String {
        match self.n { None => value.to_string(), Some(_) => format!("splat ({element} {value})") }
    }
    fn int(self) -> Option<(u32, bool)> { match self.s { Ty::Int(i) => Some((i.width(), i.is_signed())), _ => None } }
    fn is_float(self) -> bool { matches!(self.s, Ty::Float(_) | Ty::MaybeNan(_)) }
}

pub fn constant(s: Ty, bits: u128) -> String {
    match s {
        Ty::RawPointer | Ty::NonNull if bits == 0 => "null".into(),
        Ty::RawPointer | Ty::NonNull => format!("inttoptr (i64 {bits} to ptr)"),
        Ty::Float(f) | Ty::MaybeNan(f) => format!("bitcast (i{} {bits} to {})", f.width(), ll(s)),
        _ => bits.to_string(),
    }
}

impl Fun<'_, '_> {
    fn to_bool(&mut self, t: T, test: String) -> String {
        self.ins(format!("zext {} {test} to {}", t.wrap("i1"), t.wrap("i8")))
    }

    /// An intrinsic whose operands and result all have type `t`, with perhaps more constants.
    fn same(&mut self, name: &str, t: T, operands: &[&str], more: &str) -> String {
        let ty = t.ll();
        let list = operands.iter().map(|o| format!("{ty} {o}")).collect::<Vec<_>>().join(", ");
        let more = if more.is_empty() { String::new() } else { format!(", {more}") };
        self.intrinsic(&format!("llvm.{name}.{}", t.suffix()), &ty, &format!("{list}{more}"))
    }

    /// A shift's amount, in the type of what is shifted.
    fn amount(&mut self, t: T, b: &str, from: Ty) -> String {
        let (Some((to, _)), Some((own, _))) = (t.int(), T::one(from).int()) else { unreachable!() };
        if own == to { return b.into(); }
        let how = if own > to { "trunc" } else { "zext" };
        self.ins(format!("{how} {} {b} to {}", t.bits(own), t.bits(to)))
    }

    /// `b` has the same type as `a`, except for a shift or a rotation.
    pub fn binary(&mut self, op: BinaryOp, t: T, a: &str, b: &str, b_type: Ty) -> (String, Ty) {
        use BinaryOp::*;
        let ty = t.ll();
        let test = match op { Eq => "eq", Ne => "ne", Lt => "lt", Le => "le", Gt => "gt", Ge => "ge", _ => "" };
        if !test.is_empty() {
            let how = if t.is_float() {
                format!("fcmp {}{test}", if test == "ne" { "u" } else { "o" })
            } else if test == "eq" || test == "ne" {
                format!("icmp {test}")
            } else {
                format!("icmp {}{test}", if t.int().is_some_and(|i| i.1) { "s" } else { "u" })
            };
            let r = self.ins(format!("{how} {ty} {a}, {b}"));
            return (self.to_bool(t, r), Ty::Bool);
        }
        let r = if t.is_float() { self.float_binary(op, t, a, b) } else { self.int_binary(op, t, a, b, b_type) };
        (r, if op == ThreeWay { I8 } else { t.s })
    }

    fn float_binary(&mut self, op: BinaryOp, t: T, a: &str, b: &str) -> String {
        use BinaryOp::*;
        let ty = t.ll();
        let plain = match op { Add(_) => "fadd", Sub(_) => "fsub", Mul(_) => "fmul", Div(_) => "fdiv", Rem(_) => "frem", _ => "" };
        if !plain.is_empty() { return self.ins(format!("{plain} {ty} {a}, {b}")); }
        match op {
            // A NaN on the left gives the right, and of equals the first wins.
            Min(_) | Max(_) => {
                let how = if matches!(op, Min(_)) { "olt" } else { "ogt" };
                let better = self.ins(format!("fcmp {how} {ty} {b}, {a}"));
                let nan = self.ins(format!("fcmp uno {ty} {a}, {a}"));
                let i1 = t.wrap("i1");
                let takes_b = self.ins(format!("or {i1} {better}, {nan}"));
                self.ins(format!("select {i1} {takes_b}, {ty} {b}, {ty} {a}"))
            }
            Minimum(_) => self.same("minimum", t, &[a, b], ""),
            Maximum(_) => self.same("maximum", t, &[a, b], ""),
            CopySign => self.same("copysign", t, &[a, b], ""),
            _ => self.unsupported(format!("{op:?} on a float")),
        }
    }

    fn int_binary(&mut self, op: BinaryOp, t: T, a: &str, b: &str, b_type: Ty) -> String {
        use BinaryOp::*;
        let ty = t.ll();
        let bitwise = match op { BitAnd => "and", BitOr => "or", BitXor => "xor", _ => "" };
        if !bitwise.is_empty() { return self.ins(format!("{bitwise} {ty} {a}, {b}")); }
        let Some((width, signed)) = t.int() else {
            if op == BitNand && t.s == Ty::Bool {
                let both = self.ins(format!("and {ty} {a}, {b}"));
                return self.ins(format!("xor {ty} {both}, {}", t.splat(1, "i8")));
            }
            return self.unsupported(format!("{op:?} on {:?}", t.s));
        };
        let element = ll(t.s);
        let s = if signed { "s" } else { "u" };
        match op {
            BitNand => {
                let both = self.ins(format!("and {ty} {a}, {b}"));
                self.ins(format!("xor {ty} {both}, {}", t.splat(-1, &element)))
            }
            Add(Mode::Saturating) => self.same(&format!("{s}add.sat"), t, &[a, b], ""),
            Sub(Mode::Saturating) => self.same(&format!("{s}sub.sat"), t, &[a, b], ""),
            Mul(Mode::Saturating) => self.same(&format!("{s}mul.fix.sat"), t, &[a, b], "i32 0"),
            Add(_) => self.ins(format!("add {ty} {a}, {b}")),
            Sub(_) => self.ins(format!("sub {ty} {a}, {b}")),
            Mul(_) => self.ins(format!("mul {ty} {a}, {b}")),
            Div(mode) | Rem(mode) if signed && mode != Mode::Strict => {
                // LLVM's division is undefined at `MIN / -1`.
                let i1 = t.wrap("i1");
                let is_minus_one = self.ins(format!("icmp eq {ty} {b}, {}", t.splat(-1, &element)));
                let one = t.splat(1, &element);
                let safe = self.ins(format!("select {i1} {is_minus_one}, {ty} {one}, {ty} {b}"));
                let zero = t.splat(0, &element);
                let (how, other) = match op {
                    Div(Mode::Saturating) => ("sdiv", self.same("ssub.sat", t, &[&zero, a], "")),
                    Div(_) => ("sdiv", self.ins(format!("sub {ty} {zero}, {a}"))),
                    _ => ("srem", zero),
                };
                let r = self.ins(format!("{how} {ty} {a}, {safe}"));
                self.ins(format!("select {i1} {is_minus_one}, {ty} {other}, {ty} {r}"))
            }
            Div(_) => self.ins(format!("{s}div {ty} {a}, {b}")),
            Rem(_) => self.ins(format!("{s}rem {ty} {a}, {b}")),
            Min(_) => self.same(&format!("{s}min"), t, &[a, b], ""),
            Max(_) => self.same(&format!("{s}max"), t, &[a, b], ""),
            Shl(mode) | Shr(mode) => {
                let mut b = self.amount(t, b, b_type);
                if mode != Mode::Strict { b = self.ins(format!("and {ty} {b}, {}", t.splat(width - 1, &element))); }
                let how = match op { Shl(_) => "shl", _ if signed => "ashr", _ => "lshr" };
                self.ins(format!("{how} {ty} {a}, {b}"))
            }
            RotateLeft | RotateRight => {
                let b = self.amount(t, b, b_type);
                self.same(if op == RotateLeft { "fshl" } else { "fshr" }, t, &[a, a, &b], "")
            }
            ThreeWay => {
                let more = self.ins(format!("icmp {s}gt {ty} {a}, {b}"));
                let less = self.ins(format!("icmp {s}lt {ty} {a}, {b}"));
                let (more, less) = (self.to_bool(t, more), self.to_bool(t, less));
                self.ins(format!("sub {} {more}, {less}", t.wrap("i8")))
            }
            _ => self.unsupported(format!("{op:?} on an integer")),
        }
    }

    pub fn unary(&mut self, op: UnaryOp, t: T, a: &str) -> (String, Ty) {
        use UnaryOp::*;
        let ty = t.ll();
        let r = if t.is_float() {
            match op {
                Neg => self.ins(format!("fneg {ty} {a}")),
                Abs(_) => self.same("fabs", t, &[a], ""),
                Sqrt(_) => self.same("sqrt", t, &[a], ""),
                ToWhole(_, way) => {
                    let name = match way {
                        Rounding::TowardZero => "trunc", Rounding::TowardNegative => "floor", Rounding::TowardPositive => "ceil",
                        Rounding::TiesAway => "round", Rounding::TiesEven => "roundeven",
                    };
                    self.same(name, t, &[a], "")
                }
                IsNan => {
                    let r = self.ins(format!("fcmp uno {ty} {a}, {a}"));
                    return (self.to_bool(t, r), Ty::Bool);
                }
                Canonical => {
                    let nan = self.ins(format!("fcmp uno {ty} {a}, {a}"));
                    let element = ll(t.s);
                    let bits = if element == "float" { 0x7fc0_0000u128 } else { 0x7ff8_0000_0000_0000 };
                    let fixed = t.splat(constant(t.s, bits), &element);
                    self.ins(format!("select {} {nan}, {ty} {fixed}, {ty} {a}", t.wrap("i1")))
                }
                _ => self.unsupported(format!("{op:?} on a float")),
            }
        } else {
            let element = ll(t.s);
            match op {
                Neg => self.ins(format!("sub {ty} {}, {a}", t.splat(0, &element))),
                Not if t.s == Ty::Bool => self.ins(format!("xor {ty} {a}, {}", t.splat(1, "i8"))),
                Not => self.ins(format!("xor {ty} {a}, {}", t.splat(-1, &element))),
                Abs(Mode::Saturating) => {
                    let zero = t.splat(0, &element);
                    let negated = self.same("ssub.sat", t, &[&zero, a], "");
                    self.same("smax", t, &[a, &negated], "")
                }
                Abs(_) => self.same("abs", t, &[a], "i1 false"),
                LeadingZeros => self.same("ctlz", t, &[a], "i1 false"),
                TrailingZeros => self.same("cttz", t, &[a], "i1 false"),
                CountOnes => self.same("ctpop", t, &[a], ""),
                SwapBytes if element == "i8" => a.into(),
                SwapBytes => self.same("bswap", t, &[a], ""),
                ReverseBits => self.same("bitreverse", t, &[a], ""),
                _ => self.unsupported(format!("{op:?} on an integer")),
            }
        };
        (r, t.s)
    }

    /// The type that a cast goes to has as many lanes as `from`.
    pub fn cast(&mut self, rvalue: &Rvalue, from: T, to: Ty, a: &str) -> String {
        let to = T { s: to, n: from.n };
        let (f, r) = (from.ll(), to.ll());
        if f == r && !matches!(rvalue, Rvalue::SaturatingCast(..)) { return a.into(); }
        match (from.is_float(), to.is_float()) {
            (true, true) => {
                let how = if ll(from.s) == "float" { "fpext" } else { "fptrunc" };
                self.ins(format!("{how} {f} {a} to {r}"))
            }
            _ if matches!(rvalue, Rvalue::BitCast(..)) => self.ins(format!("bitcast {f} {a} to {r}")),
            (false, true) => {
                let how = if from.int().is_some_and(|i| i.1) { "sitofp" } else { "uitofp" };
                self.ins(format!("{how} {f} {a} to {r}"))
            }
            (true, false) => {
                let Some((_, signed)) = to.int() else { return self.unsupported("a float to what is no integer".into()) };
                let s = if signed { "s" } else { "u" };
                if matches!(rvalue, Rvalue::SaturatingCast(..)) {
                    let name = format!("llvm.fpto{s}i.sat.{}.{}", to.suffix(), from.suffix());
                    return self.intrinsic(&name, &r, &format!("{f} {a}"));
                }
                self.ins(format!("fpto{s}i {f} {a} to {r}"))
            }
            (false, false) => {
                let (from_width, from_signed) = from.int().unwrap_or((8, false));
                let Some((width, signed)) = to.int() else { return self.unsupported(format!("a cast to {:?}", to.s)) };
                if matches!(rvalue, Rvalue::SaturatingCast(..)) {
                    return self.clamp(from, (from_width, from_signed), (width, signed), a);
                }
                let how = if width < from_width { "trunc" } else if from_signed { "sext" } else { "zext" };
                self.ins(format!("{how} {f} {a} to {r}"))
            }
        }
    }

    fn clamp(&mut self, t: T, (from, from_signed): (u32, bool), (to, to_signed): (u32, bool), a: &str) -> String {
        // Both ranges fit in this many bits, with a sign.
        let wide = from.max(to) * 2;
        let (w, element) = (t.bits(wide), format!("i{wide}"));
        let a = self.ins(format!("{} {} {a} to {w}", if from_signed { "sext" } else { "zext" }, t.ll()));
        let most = if to_signed { (1u128 << (to - 1)) - 1 } else { u128::MAX >> (128 - to) };
        let least = if to_signed { format!("-{}", 1u128 << (to - 1)) } else { "0".into() };
        let suffix = t.suffix_of(&element);
        let (most, least) = (t.splat(most, &element), t.splat(least, &element));
        let a = self.intrinsic(&format!("llvm.smin.{suffix}"), &w, &format!("{w} {a}, {w} {most}"));
        let a = self.intrinsic(&format!("llvm.smax.{suffix}"), &w, &format!("{w} {a}, {w} {least}"));
        self.ins(format!("trunc {w} {a} to {}", t.bits(to)))
    }

    pub fn mul_add(&mut self, t: T, a: &str, b: &str, c: &str) -> String { self.same("fma", t, &[a, b, c], "") }

    pub fn funnel(&mut self, name: &str, t: T, high: &str, low: &str, amount: &str, amount_type: Ty) -> String {
        let amount = self.amount(t, amount, amount_type);
        self.same(name, t, &[high, low, &amount], "")
    }

    /// Two results, and the second one's type.
    pub fn wide(&mut self, op: WideOp, s: Ty, operands: &[String]) -> Option<(String, String)> {
        let t = T::one(s);
        let (width, signed) = t.int()?;
        let (ty, a, b) = (t.ll(), &operands[0], &operands[1]);
        let sign = if signed { "s" } else { "u" };
        match op {
            WideOp::WideningMul => {
                let w = format!("i{}", width * 2);
                let how = if signed { "sext" } else { "zext" };
                let wide: Vec<String> = operands.iter().map(|o| self.ins(format!("{how} {ty} {o} to {w}"))).collect();
                let mut r = self.ins(format!("mul {w} {}, {}", wide[0], wide[1]));
                for more in &wide[2..] { r = self.ins(format!("add {w} {r}, {more}")); }
                let low = self.ins(format!("trunc {w} {r} to {ty}"));
                let high = self.ins(format!("lshr {w} {r}, {width}"));
                Some((low, self.ins(format!("trunc {w} {high} to {ty}"))))
            }
            WideOp::WideningCarrylessMul => None,
            _ => {
                let name = match op { WideOp::OverflowingAdd => "add", WideOp::OverflowingSub => "sub", _ => "mul" };
                let pair = format!("{{ {ty}, i1 }}");
                let name = format!("llvm.{sign}{name}.with.overflow.{ty}");
                let step = |me: &mut Self, a: &str, b: &str| {
                    let r = me.intrinsic(&name, &pair, &format!("{ty} {a}, {ty} {b}"));
                    (me.ins(format!("extractvalue {pair} {r}, 0")), me.ins(format!("extractvalue {pair} {r}, 1")))
                };
                let (mut r, mut over) = step(self, a, b);
                if let Some(carry) = operands.get(2) {
                    // The true result is out of range if just one step wrapped.
                    let carry = if width > 8 { self.ins(format!("zext i8 {carry} to {ty}")) } else { carry.clone() };
                    let (next, also) = step(self, &r, &carry);
                    r = next;
                    over = self.ins(format!("xor i1 {over}, {also}"));
                }
                Some((r, self.ins(format!("zext i1 {over} to i8"))))
            }
        }
    }
}
