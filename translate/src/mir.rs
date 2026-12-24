//! MIR, and its packed byte format. The declarations mirror `rattle/compiler/mir/src`, in the same order,
//! because a variant's position is its tag.

use std::fmt;

#[derive(Debug)]
pub struct Bad(pub String, pub usize);
pub type Result<T> = std::result::Result<T, Bad>;

pub struct Reader<'a> { pub bytes: &'a [u8], pub at: usize }

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self { Reader { bytes, at: 0 } }
    pub fn bad<T>(&self, what: impl Into<String>) -> Result<T> { Err(Bad(what.into(), self.at)) }
    pub fn rest(&self) -> usize { self.bytes.len() - self.at }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.rest() { return self.bad(format!("wanted {n} bytes of {}", self.rest())); }
        let s = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
    pub fn byte(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    pub fn fixed_u32(&mut self) -> Result<u32> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    pub fn fixed_u64(&mut self) -> Result<u64> { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    pub fn counted(&mut self) -> Result<&'a [u8]> { let n = self.fixed_u32()? as usize; self.take(n) }
    pub fn end(&self) -> Result<()> { if self.rest() == 0 { Ok(()) } else { self.bad(format!("{} bytes left over", self.rest())) } }
}

pub trait Pack: Sized { fn read(r: &mut Reader) -> Result<Self>; }

impl Pack for bool { fn read(r: &mut Reader) -> Result<Self> { Ok(r.byte()? != 0) } }
impl Pack for u32 {
    fn read(r: &mut Reader) -> Result<Self> { match r.byte()? { 255 => r.fixed_u32(), n => Ok(n as u32) } }
}
impl Pack for u64 { fn read(r: &mut Reader) -> Result<Self> { r.fixed_u64() } }
impl Pack for u128 {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok(match r.byte()? {
            0 => u32::read(r)? as u128,
            1 => r.fixed_u64()? as u128,
            2 => { let low = r.fixed_u64()? as u128; low | (r.fixed_u64()? as u128) << 64 }
            t => return r.bad(format!("u128 tag {t}")),
        })
    }
}
impl Pack for i64 {
    fn read(r: &mut Reader) -> Result<Self> {
        let negative = bool::read(r)?;
        let distance = r.fixed_u64()? as i64;
        if distance < 0 { return r.bad("i64 out of range"); }
        Ok(if negative { -1 - distance } else { distance })
    }
}
impl<T: Pack> Pack for Option<T> {
    fn read(r: &mut Reader) -> Result<Self> {
        match r.byte()? { 0 => Ok(None), 1 => Ok(Some(T::read(r)?)), t => r.bad(format!("option tag {t}")) }
    }
}
impl<A: Pack, B: Pack> Pack for (A, B) { fn read(r: &mut Reader) -> Result<Self> { Ok((A::read(r)?, B::read(r)?)) } }
impl<T: Pack> Pack for Box<T> { fn read(r: &mut Reader) -> Result<Self> { Ok(Box::new(T::read(r)?)) } }

/// A list's count and its bytes. A count of none with bytes is a string, which only constants have.
fn raw_list<'a>(r: &mut Reader<'a>) -> Result<(u32, &'a [u8])> {
    match u32::read(r)? { 0 => Ok((0, &[])), n => Ok((n - 1, r.counted()?)) }
}
fn elements<T: Pack>(count: u32, bytes: &[u8]) -> Result<Vec<T>> {
    let mut inner = Reader::new(bytes);
    let out = (0..count).map(|_| T::read(&mut inner)).collect::<Result<_>>()?;
    inner.end()?;
    Ok(out)
}
impl<T: Pack> Pack for Vec<T> {
    fn read(r: &mut Reader) -> Result<Self> { let (n, bytes) = raw_list(r)?; elements(n, bytes) }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub u64);
impl fmt::Debug for ItemId { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "#{:016x}", self.0) } }
impl Pack for ItemId { fn read(r: &mut Reader) -> Result<Self> { Ok(ItemId(r.fixed_u64()?)) } }

macro_rules! pack {
    ($(#[$m:meta])* struct $name:ident { $($field:ident: $ty:ty,)+ } $($rest:tt)*) => {
        #[derive(Debug, Clone)] $(#[$m])* pub struct $name { $(pub $field: $ty,)+ }
        impl Pack for $name { fn read(r: &mut Reader) -> Result<Self> { Ok($name { $($field: Pack::read(r)?,)+ }) } }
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
        }
        pack! { $($rest)* }
    };
    () => {};
}

pub type Local = u32;
pub type TermIndex = u32;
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

#[derive(Clone)]
pub struct CallName(pub String);
impl fmt::Debug for CallName { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) } }
impl Pack for CallName {
    fn read(r: &mut Reader) -> Result<Self> { Ok(CallName(String::from_utf8_lossy(r.counted()?).into_owned())) }
}

#[derive(Debug, Clone)]
pub enum Constants { Bytes(Vec<u8>), Each(Vec<Constant>) }
impl Pack for Constants {
    fn read(r: &mut Reader) -> Result<Self> {
        let (n, bytes) = raw_list(r)?;
        if n == 0 && !bytes.is_empty() { return Ok(Constants::Bytes(bytes.to_vec())); }
        Ok(Constants::Each(elements(n, bytes)?))
    }
}
