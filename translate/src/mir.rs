// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! MIR, and its packed byte format. The declarations mirror `rattle/compiler/mir/src`, in the same order,
//! because a variant's position is its tag.

use std::fmt;

/// What is wrong with some bytes, and at which byte of the file.
#[derive(Debug)]
pub struct Bad(pub String, pub usize);

/// Something that was read, or why it can't be.
pub type Result<T> = std::result::Result<T, Bad>;

/// Some of a file's bytes, and how many of them have been read.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// Where in the file these bytes start.
    start: usize,
    /// How many lists these bytes are in.
    depth: u32,
}

/// The deepest nesting of lists, which statements and constants are in. They are read, translated and
/// dropped by recursion, so without a limit a file could overflow the stack.
pub const MAX_NESTING: u32 = 1 << 15;

impl<'a> Reader<'a> {
    /// Reads a whole file.
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader {
            bytes,
            at: 0,
            start: 0,
            depth: 0,
        }
    }

    /// Fails here, for this reason.
    pub fn bad<T>(&self, what: impl Into<String>) -> Result<T> {
        Err(Bad(what.into(), self.start + self.at))
    }

    /// The bytes that haven't been read.
    pub fn rest(&self) -> &'a [u8] {
        &self.bytes[self.at..]
    }

    /// Takes this many bytes.
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let rest = self.rest();
        let Some((taken, _)) = rest.split_at_checked(count) else {
            return self.bad(format!(
                "{count} bytes are wanted, but {} are left",
                rest.len()
            ));
        };
        self.at += count;
        Ok(taken)
    }

    /// Takes this many bytes, to be read on their own.
    pub fn part(&mut self, count: usize) -> Result<Reader<'a>> {
        let start = self.start + self.at;
        Ok(Reader {
            bytes: self.take(count)?,
            at: 0,
            start,
            depth: self.depth,
        })
    }

    /// Takes one byte.
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// Takes a number of 4 bytes, the lowest first.
    pub fn fixed_u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes(
            bytes.try_into().expect("4 bytes were taken"),
        ))
    }

    /// Takes a number of 8 bytes, the lowest first.
    pub fn fixed_u64(&mut self) -> Result<u64> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes(
            bytes.try_into().expect("8 bytes were taken"),
        ))
    }

    /// Takes a length of 4 bytes, and as many bytes to be read on their own.
    pub fn counted(&mut self) -> Result<Reader<'a>> {
        let count = self.fixed_u32()?;
        self.part(count as usize)
    }

    /// Takes the text that is left.
    pub fn text(&mut self) -> Result<String> {
        let Ok(text) = std::str::from_utf8(self.rest()) else {
            return self.bad("a name isn't UTF-8");
        };
        self.at = self.bytes.len();
        Ok(text.to_string())
    }

    /// Fails unless everything has been read.
    pub fn end(&self) -> Result<()> {
        match self.rest().len() {
            0 => Ok(()),
            count => self.bad(format!("{count} bytes are left over")),
        }
    }
}

/// What packed MIR has.
pub trait Pack: Sized {
    /// Takes one.
    fn read(r: &mut Reader) -> Result<Self>;

    /// Adds one to the end, as `read` takes it. The translator only reads. This is for tools that change a program.
    fn write(&self, out: &mut Vec<u8>);
}

impl Pack for bool {
    fn read(r: &mut Reader) -> Result<Self> {
        match r.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            other => r.bad(format!("{other} was given for a bool")),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
}

impl Pack for u32 {
    fn read(r: &mut Reader) -> Result<Self> {
        match r.byte()? {
            255 => r.fixed_u32(),
            n => Ok(n as u32),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        match u8::try_from(*self) {
            Ok(short) if short < 255 => out.push(short),
            _ => {
                out.push(255);
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    }
}

impl Pack for u64 {
    fn read(r: &mut Reader) -> Result<Self> {
        r.fixed_u64()
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

impl Pack for u128 {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok(match r.byte()? {
            0 => u32::read(r)? as u128,
            1 => r.fixed_u64()? as u128,
            2 => {
                let low = r.fixed_u64()? as u128;
                low | (r.fixed_u64()? as u128) << 64
            }
            tag => return r.bad(format!("u128 has no variant {tag}")),
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        if let Ok(short) = u32::try_from(*self) {
            out.push(0);
            short.write(out);
        } else if let Ok(middle) = u64::try_from(*self) {
            out.push(1);
            middle.write(out);
        } else {
            out.push(2);
            out.extend_from_slice(&self.to_le_bytes());
        }
    }
}

impl Pack for i64 {
    fn read(r: &mut Reader) -> Result<Self> {
        let is_negative = bool::read(r)?;
        let Ok(distance) = i64::try_from(r.fixed_u64()?) else {
            return r.bad("a number doesn't fit in an i64");
        };
        Ok(if is_negative { -1 - distance } else { distance })
    }

    fn write(&self, out: &mut Vec<u8>) {
        (*self < 0).write(out);
        let distance = if *self < 0 { -1 - *self } else { *self };
        out.extend_from_slice(&distance.to_le_bytes());
    }
}

impl<T: Pack> Pack for Option<T> {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok(if bool::read(r)? {
            Some(T::read(r)?)
        } else {
            None
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.is_some().write(out);
        if let Some(value) = self {
            value.write(out);
        }
    }
}

impl<A: Pack, B: Pack> Pack for (A, B) {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok((A::read(r)?, B::read(r)?))
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out);
        self.1.write(out);
    }
}

/// A list's count and its bytes. A count of none with bytes is a string, which only constants have.
fn raw_list<'a>(r: &mut Reader<'a>) -> Result<(u32, Reader<'a>)> {
    match u32::read(r)? {
        0 => Ok((0, r.part(0)?)),
        n => {
            let mut own = r.counted()?;
            own.depth += 1;
            if own.depth > MAX_NESTING {
                return own.bad(format!("lists are nested more than {MAX_NESTING} deep"));
            }
            Ok((n - 1, own))
        }
    }
}

fn elements<T: Pack>(count: u32, mut bytes: Reader) -> Result<Vec<T>> {
    let all = (0..count)
        .map(|_| T::read(&mut bytes))
        .collect::<Result<_>>()?;
    bytes.end()?;
    Ok(all)
}

/// Adds a list of this many elements, whose bytes are given.
fn write_raw_list(count: usize, bytes: &[u8], out: &mut Vec<u8>) {
    let fits = |number: usize| u32::try_from(number).expect("a list is shorter than 4 GiB");
    fits(count + 1).write(out);
    out.extend_from_slice(&fits(bytes.len()).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn write_elements<T: Pack>(elements: &[T], out: &mut Vec<u8>) {
    if elements.is_empty() {
        return 0u32.write(out);
    }
    let mut own = Vec::new();
    elements.iter().for_each(|element| element.write(&mut own));
    write_raw_list(elements.len(), &own, out);
}

impl<T: Pack> Pack for Vec<T> {
    fn read(r: &mut Reader) -> Result<Self> {
        let (count, bytes) = raw_list(r)?;
        elements(count, bytes)
    }

    fn write(&self, out: &mut Vec<u8>) {
        write_elements(self, out);
    }
}

/// An item, by the hash of its path.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub u64);
impl fmt::Debug for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "#{:016x}", self.0)
    }
}
impl Pack for ItemId {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok(ItemId(r.fixed_u64()?))
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out);
    }
}

/// Adds the fields of an enum's value, if it is of this variant.
macro_rules! write_variant {
    ($value:ident, $out:ident, $name:ident::$variant:ident) => {
        matches!($value, $name::$variant)
    };
    ($value:ident, $out:ident, $name:ident::$variant:ident, $($ty:ty),+) => {
        write_variant!(@named $value, $out, $name::$variant, [a b c d e], [], $($ty),+)
    };
    (@named $value:ident, $out:ident, $name:ident::$variant:ident, [$next:ident $($free:ident)*], [$($field:ident)*], $ty:ty $(, $more:ty)*) => {
        write_variant!(@named $value, $out, $name::$variant, [$($free)*], [$($field)* $next] $(, $more)*)
    };
    (@named $value:ident, $out:ident, $name:ident::$variant:ident, [$($free:ident)*], [$($field:ident)+]) => {
        if let $name::$variant($($field),+) = $value {
            $($field.write($out);)+
            true
        } else {
            false
        }
    };
}

macro_rules! pack {
    ($(#[$m:meta])* struct $name:ident { $($field:ident: $ty:ty,)+ } $($rest:tt)*) => {
        #[derive(Debug, Clone)] $(#[$m])* pub struct $name { $(pub $field: $ty,)+ }
        impl Pack for $name {
            fn read(r: &mut Reader) -> Result<Self> { Ok($name { $($field: Pack::read(r)?,)+ }) }
            fn write(&self, out: &mut Vec<u8>) { $(self.$field.write(out);)+ }
        }
        pack! { $($rest)* }
    };
    ($(#[$m:meta])* enum $name:ident { $($variant:ident $(($($ty:ty),+))?,)+ } $($rest:tt)*) => {
        #[derive(Debug, Clone)] $(#[$m])* pub enum $name { $($variant $(($($ty),+))?,)+ }
        impl Pack for $name {
            #[allow(unused_assignments)]
            fn read(r: &mut Reader) -> Result<Self> {
                let tag = r.byte()?;
                let mut n = 0u8;
                $(if tag == n { return Ok($name::$variant $(($(<$ty as Pack>::read(r)?),+))?); } n += 1;)+
                r.bad(format!("{} has no variant {tag}", stringify!($name)))
            }
            #[allow(unused_assignments)]
            fn write(&self, out: &mut Vec<u8>) {
                let at = out.len();
                let mut n = 0u8;
                out.push(n);
                $(if write_variant!(self, out, $name::$variant $($(, $ty)+)?) { out[at] = n; return; } n += 1;)+
            }
        }
        pack! { $($rest)* }
    };
    () => {};
}

/// A parameter or a variable, by its position among both.
pub type Local = u32;

/// A generic parameter or a term, by its position among both.
pub type TermIndex = u32;

/// Statements that run in order.
pub type Body = Vec<Statement>;

pack! {
    #[derive(Copy, PartialEq, Eq, Hash)] enum IntTy { U8, U16, U32, U64, U128, I8, I16, I32, I64, I128, }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Format { Binary32, Binary64, }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Ty {
        Unit, Bool, Usize, Isize, RawPointer, NonNull, Int(IntTy), Float(Format), MaybeNan(Format), Term(TermIndex),
    }
    enum Term {
        Type(Ty), FixedArray(Ty, u64), FixedSimd(Ty, u32), MaybeUninit(Ty), Named(ItemId, Vec<TermIndex>), Const(u64),
        Array(TermIndex, TermIndex), Simd(TermIndex, TermIndex), Impl(ItemId, Vec<TermIndex>), Part(TermIndex, u32),
        Apply(TermIndex, Vec<TermIndex>),
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Mode { Strict, Wrapping, Saturating, AnyNan, }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Rounding { TowardZero, TowardNegative, TowardPositive, TiesAway, TiesEven, }
    #[derive(Copy, PartialEq, Eq, Hash)] enum UnaryOp {
        Neg, Not, Abs(Mode), LeadingZeros, TrailingZeros, CountOnes, SwapBytes, ReverseBits, IsNan, Canonical,
        Sqrt(Mode), ToWhole(Mode, Rounding),
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum BinaryOp {
        Add(Mode), Sub(Mode), Mul(Mode), Div(Mode), Rem(Mode), Min(Mode), Max(Mode), Minimum(Mode), Maximum(Mode),
        CopySign, BitAnd, BitOr, BitXor, BitNand, Shl(Mode), Shr(Mode), RotateLeft, RotateRight, BitDeposit, BitExtract,
        CarrylessMul, Eq, Ne, Lt, Le, Gt, Ge, ThreeWay,
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum WideOp {
        OverflowingAdd, OverflowingSub, OverflowingMul, WideningMul, WideningCarrylessMul,
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum BulkOp { CopyBytes, CopyNonoverlapping, FillBytes, CompareBytes, }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Ordering { AcquireRelease, SeqCst, }
    enum Intrinsic {
        Wide(WideOp, Ty), FunnelShl, FunnelShr, Select(Ty), Repeat(Ty), BlackBox(Ty), Transmute(Ty, Ty), Prefetch,
        SpinLoop, Offset, Distance, Addr, WithAddr, ExposeProvenance, WithExposedProvenance, MapPages, UnmapPages,
        AtomicLoad(Ordering, Ty), AtomicStore(Ordering, Ty), Swap(Ordering, Ty), CompareExchange(Ordering, Ty),
        Fetch(BinaryOp, Ordering, Ty), Fence, Spawn, Wait, Wake, SystemCall(CallName), RemapPages,
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Operand { Copy(Local), Constant(Ty, u64), WideConstant(Ty, u128), }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Projection { Field(u32, u32), Element(Operand), Further(Operand), Unaligned, }
    struct Place { pointer: Operand, ty: Ty, projections: Vec<Projection>, }
    #[derive(Copy, PartialEq, Eq, Hash)] enum GenericArg { Known(TermIndex), FromTable(Operand), TablePart(Operand, u32), }
    enum FunctionRef {
        Function(ItemId, Vec<GenericArg>), Method(GenericArg, ItemId, u32, Vec<GenericArg>), Indirect(Operand),
        IndirectC(Operand),
    }
    enum Rvalue {
        Operand(Operand), Unary(UnaryOp, Ty, Operand), Binary(BinaryOp, Ty, Operand, Operand),
        MulAdd(Mode, Ty, Operand, Operand, Operand), Cast(Ty, Ty, Operand), TruncatingCast(Ty, Ty, Operand),
        SaturatingCast(Ty, Ty, Operand), BitCast(Ty, Ty, Operand), RoundingCast(Mode, Ty, Ty, Operand),
        ChooseBits(Format, Operand), Construct(Ty, u32, Vec<Operand>), Extract(Operand, u32, u32), VariantOf(Operand),
        Load(Place), AddressOf(Place), VariantAt(Place), SizeOf(Ty), AlignOf(Ty), SizeFrom(GenericArg),
        AlignFrom(GenericArg), ConstValue(TermIndex), IsSame(GenericArg, GenericArg), FunctionPointer(FunctionRef),
        CFunctionPointer(ItemId), TablePointer(TermIndex), StaticPointer(ItemId), ThreadLocalPointer(ItemId),
        Intrinsic(Intrinsic, Vec<Operand>),
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum Mask { TrueLanes(Operand), TopBits(Operand), SetBits(Operand), FirstLanes(Operand), }
    enum VectorOp {
        EachLane(Rvalue), AllOnesIf(Rvalue), LaneIndices, Select(Mask, Operand, Operand), Fold(BinaryOp, Operand, Operand),
        GetLane(Operand, Operand), SetLane(Operand, Operand, Operand), Shuffle(Operand, Operand, Vec<u32>),
        ShuffleBy(Operand, Operand, Operand), Swizzle(Option<u32>, Operand, Operand), ToBools(Mask), ToBitmask(Operand),
        FromArray(Operand), ToArray(Operand), Reinterpret(Operand), MaskedLoad(Mask, Operand, Operand),
        Gather(Mask, Operand, Operand), MaskedStore(Mask, Operand, Operand), Scatter(Mask, Operand, Operand),
        Sha256Rounds(Operand, Operand), Sha256Schedule(Operand),
    }
    #[derive(Copy, PartialEq, Eq, Hash)] enum AbortKind { UserAbort, StackOverflow, HeapOverflow, TypeOverflow, TableOverflow, }
    struct Arm { keys: Vec<u128>, body: Body, }
    enum Statement {
        Assign(Local, Rvalue), Store(Place, Operand), Vector(Local, VectorOp), Bulk(Local, BulkOp, Vec<Operand>),
        Call(Local, FunctionRef, Vec<Operand>), ReadConstant(Local, GenericArg, ItemId, u32), WithStorage(Local, Ty, Body),
        WithWitness(Operand, ItemId, Vec<Term>, Vec<Ty>, Body), Cond(Operand, Body, Body), Switch(Operand, Vec<Arm>, Body),
        Block(Body), Loop(Body), Exit(u32), Return(Operand), Label(u32), Abort(AbortKind), Unreachable,
    }
    struct Generics { parameter_count: u32, terms: Vec<Term>, }
    enum Entry { Start, Resume(Place, Local, u32), }
    struct Function { generics: Generics, parameters: Vec<Ty>, result: Ty, variables: Vec<Ty>, entry: Entry, body: Body, }
    struct Repr { orders: Vec<Vec<u32>>, discriminants: Vec<i64>, tag: Option<IntTy>, align: u64, valid: Option<(u64, u64)>, }
    struct TypeDefinition { generics: Generics, variants: Vec<Vec<Ty>>, repr: Repr, hides_niche: bool, }
    struct Method { function: ItemId, arguments: Vec<TermIndex>, }
    enum ImplConstant { InStatic(ItemId), Forwarded(TermIndex, ItemId, u32), ConstParameter(TermIndex), }
    struct Impl { trait_id: ItemId, generics: Generics, parts: Vec<TermIndex>, constants: Vec<ImplConstant>, methods: Vec<Method>, }
    struct ThreadLocal { terms: Vec<Term>, ty: Ty, }
    struct Static { id: ItemId, terms: Vec<Term>, ty: Ty, initial: Constant, writable: bool, }
    enum Declaration { Type(TypeDefinition), Impl(Impl), ThreadLocal(ThreadLocal), Static(Static), }
    enum Constant {
        Scalar(Ty, u128), Aggregate(Ty, u32, Constants), Function(ItemId, Vec<TermIndex>), Table(TermIndex),
        Static(ItemId, u64), Repeat(Ty, u64, Constants),
    }
}

/// A Linux system call's name.
#[derive(Clone)]
pub struct CallName(pub String);
impl fmt::Debug for CallName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl Pack for CallName {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok(CallName(r.counted()?.text()?))
    }

    fn write(&self, out: &mut Vec<u8>) {
        let length = u32::try_from(self.0.len()).expect("a name is shorter than 4 GiB");
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(self.0.as_bytes());
    }
}

/// The fields of a constant. Those that are single bytes may be a string.
#[derive(Debug, Clone)]
pub enum Constants {
    Bytes(Vec<u8>),
    Each(Vec<Constant>),
}
impl Pack for Constants {
    fn read(r: &mut Reader) -> Result<Self> {
        let (count, bytes) = raw_list(r)?;
        if count == 0 && !bytes.rest().is_empty() {
            return Ok(Constants::Bytes(bytes.rest().to_vec()));
        }
        Ok(Constants::Each(elements(count, bytes)?))
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Constants::Bytes(bytes) => write_raw_list(0, bytes, out),
            Constants::Each(all) => write_elements(all, out),
        }
    }
}
