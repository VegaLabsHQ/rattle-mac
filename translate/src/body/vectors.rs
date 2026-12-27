// Modified by VegaLabs from the port of roscopeco/rattle to macOS (Apache-2.0). ORIGINS.md has the original.

//! Operations on vectors. What each means is in `logic/semantics/denotation/src/Vectors.antt`.
//!
//! No source has most of them yet, so what is written for those is simple and not fast.

use super::{Fun, Kind, V, Val};
use crate::arith::{T, U32, U64, ll};
use crate::mir::{BinaryOp, IntTy, Local, Mask, Mode, Operand, Ty, VectorOp};
use crate::types::{Known, refused};

/// Where the lanes of a vector are in memory.
#[derive(Clone, Copy)]
enum Addresses<'o> {
    /// One after the other, from this pointer on.
    From(&'o Operand),
    /// Each where its lane of this vector points.
    Scattered(&'o Operand),
}

/// How many lanes a vector has.
fn lanes(of: T) -> Known<u64> {
    of.n.map_or_else(|| refused("a vector is needed where a scalar is"), Ok)
}

/// The number of each lane, as a constant vector of integers of this width. A number that doesn't fit loses its
/// high bits, since a type may have more lanes than that if nothing uses their numbers.
fn lane_numbers(width: u32, count: u64) -> String {
    let mask = u64::MAX >> (64 - width.min(64));
    let list: Vec<String> = (0..count)
        .map(|lane| format!("i{width} {}", lane & mask))
        .collect();
    format!("<{}>", list.join(", "))
}

impl Fun<'_, '_> {
    /// The active lanes, as a vector of `i1`.
    fn mask(&mut self, mask: &Mask, n: u64) -> Known<String> {
        let i1 = format!("<{n} x i1>");
        match mask {
            Mask::TrueLanes(source) => {
                let (s, t) = self.lanes_of(source, Some(n))?;
                Ok(self.ins(format_args!("trunc {} {s} to {i1}", t.ll())))
            }
            Mask::TopBits(source) => {
                let (s, t) = self.lanes_of(source, Some(n))?;
                Ok(self.ins(format_args!("icmp slt {} {s}, zeroinitializer", t.ll())))
            }
            Mask::SetBits(source) => {
                let (mut s, t) = self.value(source)?;
                let own = self.size(self.unit.types.scalar(t.s))? * 8;
                if own != n {
                    let how = if own > n { "trunc" } else { "zext" };
                    s = self.ins(format_args!("{how} i{own} {s} to i{n}"));
                }
                Ok(self.ins(format_args!("bitcast i{n} {s} to {i1}")))
            }
            Mask::FirstLanes(source) => {
                let (s, t) = self.value(source)?;
                let Ty::Int(int) = t.s else {
                    return self.meaningless(format_args!("a mask of the first {:?}", t.s));
                };
                // The count isn't negative. In this many bits, it and the number of any lane fit.
                let width = int.width().max(64);
                let count = self.widened(int, &s, width);
                let count = self.splat(&format!("i{width}"), &count, n);
                let numbers = lane_numbers(width, n);
                Ok(self.ins(format_args!("icmp ult <{n} x i{width}> {numbers}, {count}")))
            }
        }
    }

    /// An integer that isn't negative, or is only used where it isn't, with at least as many bits.
    fn widened(&mut self, int: IntTy, s: &str, width: u32) -> String {
        if int.width() == width {
            return s.to_string();
        }
        self.ins(format_args!("zext i{} {s} to i{width}", int.width()))
    }

    /// A vector's lane.
    fn lane(&mut self, s: &str, t: T, lane: u64) -> String {
        self.ins(format_args!("extractelement {} {s}, i64 {lane}", t.ll()))
    }

    /// A vector's lane whose number isn't known. LLVM keeps the vector in memory for this anyway.
    ///
    /// It has no instruction of LLVM's for vectors, since LLVM takes several of those for one lookup in a table of bytes: when their
    /// numbers are the lanes of one vector, and what they give becomes another one, of 8 or 16 bytes. LLVM doesn't look at the type of
    /// the vector that they read, and gives wrong lanes if that has another number of lanes or longer ones (llvm/llvm-project#255168).
    fn lane_from_memory(&mut self, s: &str, t: T, index: &str, u: T) -> Known<String> {
        let size = self.size(self.unit.types.scalar(t.s))? * lanes(t)?;
        let (all, element) = (self.scratch(size, 16), ll(t.s));
        self.line(format_args!("store {} {s}, ptr {all}, align 16", t.ll()));
        let Ty::Int(int) = u.s else {
            return self.meaningless(format_args!("the lane number {:?}", u.s));
        };
        // One of fewer bits than an address would be negative if its highest bit is set.
        let width = int.width().max(64);
        let index = self.widened(int, index, width);
        let at = self.ins(format_args!(
            "getelementptr {element}, ptr {all}, i{width} {index}"
        ));
        Ok(self.ins(format_args!("load {element}, ptr {at}, align 1")))
    }

    /// Makes a vector of what this gives for each lane, from the first up.
    fn each_lane(
        &mut self,
        own: T,
        mut make: impl FnMut(&mut Self, u64) -> Known<String>,
    ) -> Known<String> {
        let (ty, element) = (own.ll(), ll(own.s));
        let mut all = String::from("poison");
        for lane in 0..lanes(own)? {
            let value = make(self, lane)?;
            all = self.ins(format_args!(
                "insertelement {ty} {all}, {element} {value}, i64 {lane}"
            ));
        }
        Ok(all)
    }

    pub(super) fn vector(&mut self, target: Local, op: &VectorOp) -> Known<()> {
        let c = self.held(target)?.c;
        let own = match self.unit.kind(c)? {
            Kind::Value(t) => t,
            _ => T::one(U64),
        };
        let own_lanes = own.n;
        let lane_type = self.unit.types.scalar(own.s);
        let r = match op {
            VectorOp::EachLane(rvalue) => {
                let (s, ty) = self.arithmetic(rvalue, own_lanes)?;
                self.check_scalar(lane_type, ty)?;
                s
            }
            VectorOp::AllOnesIf(rvalue) => {
                let (s, _) = self.arithmetic(rvalue, own_lanes)?;
                let (i8, i1) = (own.wrap("i8"), own.wrap("i1"));
                let test = self.ins(format_args!("trunc {i8} {s} to {i1}"));
                self.ins(format_args!("sext {i1} {test} to {}", own.ll()))
            }
            VectorOp::LaneIndices => match own.s {
                Ty::Int(int) => lane_numbers(int.width(), lanes(own)?),
                _ => return self.meaningless(format_args!("a lane's number as {:?}", own.s)),
            },
            VectorOp::Select(mask, a, b) => {
                let mask = self.mask(mask, lanes(own)?)?;
                let (a, b) = (
                    self.lanes_of(a, own_lanes)?.0,
                    self.lanes_of(b, own_lanes)?.0,
                );
                let (i1, ty) = (own.wrap("i1"), own.ll());
                self.ins(format_args!("select {i1} {mask}, {ty} {a}, {ty} {b}"))
            }
            VectorOp::Fold(op, start, source) => {
                let (mut so_far, first) = self.value(start)?;
                let (s, t) = self.value(source)?;
                let mut ty = first.s;
                for lane in 0..lanes(t)? {
                    let next = self.lane(&s, t, lane);
                    (so_far, ty) = self.binary(*op, T::one(ty), &so_far, &next, t.s)?;
                }
                self.check_scalar(lane_type, ty)?;
                so_far
            }
            VectorOp::GetLane(source, index) => {
                let ((s, t), (index, u)) = (self.value(source)?, self.value(index)?);
                if index.starts_with('%') {
                    self.lane_from_memory(&s, t, &index, u)?
                } else {
                    let index = format!("{} {index}", u.ll());
                    self.ins(format_args!("extractelement {} {s}, {index}", t.ll()))
                }
            }
            VectorOp::SetLane(source, index, new) => {
                let ((s, t), (index, u)) = (self.value(source)?, self.value(index)?);
                let (new, v) = self.value(new)?;
                let (new, index) = (format!("{} {new}", v.ll()), format!("{} {index}", u.ll()));
                self.ins(format_args!("insertelement {} {s}, {new}, {index}", t.ll()))
            }
            VectorOp::Shuffle(a, b, indices) => {
                let (a, b) = (self.value(a)?, self.value(b)?);
                self.shuffle(a, b, indices)?
            }
            VectorOp::ShuffleBy(a, b, indices) => {
                let (a, b) = (self.value(a)?, self.value(b)?);
                let indices = self.lanes_of(indices, own_lanes)?;
                self.shuffle_by(own, a, b, indices)?
            }
            VectorOp::Swizzle(block, table, indices) => {
                let ((table, t), (indices, u)) =
                    (self.value(table)?, self.lanes_of(indices, own_lanes)?);
                self.swizzle(own, *block, (&table, t), (&indices, u))?
            }
            VectorOp::ToBools(mask) => {
                let mask = self.mask(mask, lanes(own)?)?;
                self.ins(format_args!(
                    "zext {} {mask} to {}",
                    own.wrap("i1"),
                    own.ll()
                ))
            }
            VectorOp::ToBitmask(source) => {
                let (s, t) = self.value(source)?;
                let n = lanes(t)?;
                if n > 64 {
                    // The type checker takes this if the count is a parameter. It is then undefined.
                    self.unreachable();
                    return Ok(());
                }
                let bits = if t.s == Ty::Bool {
                    self.ins(format_args!("trunc {} {s} to {}", t.ll(), t.wrap("i1")))
                } else {
                    self.ins(format_args!("icmp slt {} {s}, zeroinitializer", t.ll()))
                };
                let bits = self.ins(format_args!("bitcast <{n} x i1> {bits} to i{n}"));
                if n == 64 {
                    bits
                } else {
                    self.ins(format_args!("zext i{n} {bits} to i64"))
                }
            }
            // As if it were stored, and then loaded as the other type.
            VectorOp::FromArray(source)
            | VectorOp::ToArray(source)
            | VectorOp::Reinterpret(source) => {
                let val = self.read(source)?;
                let (from, to) = (self.size(val.c)?, self.size(c)?);
                if from != to {
                    return self.meaningless(format_args!("{from} bytes as {to} others"));
                }
                let at = self.in_memory(&val)?;
                let loaded = self.load(&at, c, 1)?;
                return self.set(target, loaded);
            }
            VectorOp::MaskedLoad(mask, pointer, fallback) => {
                self.load_lanes(own, mask, Addresses::From(pointer), fallback)?
            }
            VectorOp::Gather(mask, pointers, fallback) => {
                self.load_lanes(own, mask, Addresses::Scattered(pointers), fallback)?
            }
            VectorOp::MaskedStore(mask, pointer, source) => {
                return self.store_lanes(target, mask, Addresses::From(pointer), source);
            }
            VectorOp::Scatter(mask, pointers, source) => {
                return self.store_lanes(target, mask, Addresses::Scattered(pointers), source);
            }
            VectorOp::Sha256Rounds(state, words) => {
                let state = self.words_in(state, 8)?;
                let words = self.words_in(words, 4)?;
                let all = self.sha256_rounds(state, &words)?;
                self.vector_of_words(own, &all)?
            }
            VectorOp::Sha256Schedule(words) => {
                let words = self.words_in(words, 16)?;
                let all = self.sha256_schedule(&words)?;
                self.vector_of_words(own, &all)?
            }
        };
        self.set_value(target, r)
    }

    // ---- Moving lanes

    /// The lanes with these numbers of one vector and then another, which may have another count.
    fn shuffle(
        &mut self,
        (a, t): (String, T),
        (b, u): (String, T),
        indices: &[u32],
    ) -> Known<String> {
        self.check_scalar(self.unit.types.scalar(t.s), u.s)?;
        let (first, second) = (lanes(t)?, lanes(u)?);
        // LLVM takes only two vectors of one type. What the shorter lacks isn't used.
        let most = first.max(second);
        let wide = T { n: Some(most), ..t };
        let mut lengthened = |s: String, t: T, count: u64| {
            if count == most {
                return s;
            }
            let ty = t.ll();
            let list: Vec<String> = (0..most)
                .map(|lane| {
                    if lane < count {
                        format!("i32 {lane}")
                    } else {
                        "i32 poison".into()
                    }
                })
                .collect();
            let list = list.join(", ");
            self.ins(format_args!(
                "shufflevector {ty} {s}, {ty} poison, <{most} x i32> <{list}>"
            ))
        };
        let (a, b) = (lengthened(a, t, first), lengthened(b, u, second));
        let mut list = Vec::new();
        for index in indices {
            let index = u64::from(*index);
            list.push(match index {
                _ if index < first => format!("i32 {index}"),
                _ if index < first + second => format!("i32 {}", index - first + most),
                _ => {
                    return self
                        .meaningless(format_args!("the lane {index} of {first} and {second}"));
                }
            });
        }
        let (ty, count, list) = (wide.ll(), list.len(), list.join(", "));
        Ok(self.ins(format_args!(
            "shufflevector {ty} {a}, {ty} {b}, <{count} x i32> <{list}>"
        )))
    }

    /// The same for numbers that are only known when the program runs. All of them are in range.
    fn shuffle_by(
        &mut self,
        own: T,
        (a, t): (String, T),
        (b, u): (String, T),
        (indices, v): (String, T),
    ) -> Known<String> {
        self.check_scalar(self.unit.types.scalar(t.s), u.s)?;
        let Ty::Int(int) = v.s else {
            return self.meaningless(format_args!("{:?} as the number of a lane", v.s));
        };
        let (table, size) = self.in_a_row(&[(&a, t), (&b, u)])?;
        self.each_lane(own, |me, lane| {
            let index = me.lane(&indices, v, lane);
            let width = int.width().max(64);
            let index = me.widened(int, &index, width);
            let index = me.low_word(width, &index);
            Ok(me.entry(&table, size, own, &index))
        })
    }

    /// Puts the lanes of these vectors in memory, one after the other. Gives the address of the first, and how
    /// many bytes each has.
    fn in_a_row(&mut self, vectors: &[(&str, T)]) -> Known<(String, u64)> {
        let size = self.size(self.unit.types.scalar(vectors[0].1.s))?;
        let mut count = 0;
        for (_, t) in vectors {
            count += lanes(*t)?;
        }
        let table = self.scratch(count * size, size);
        let mut done = 0;
        for (s, t) in vectors {
            let at = self.moved(&table, done * size);
            self.line(format_args!("store {} {s}, ptr {at}, align {size}", t.ll()));
            done += lanes(*t)?;
        }
        Ok((table, size))
    }

    /// A lane of vectors that are in memory.
    fn entry(&mut self, table: &str, size: u64, own: T, index: &str) -> String {
        let at = self.stepped(table, size, index);
        self.ins(format_args!("load {}, ptr {at}, align {size}", ll(own.s)))
    }

    /// The low half of an integer that is wider than a word, or else the integer.
    fn low_word(&mut self, width: u32, s: &str) -> String {
        if width <= 64 {
            return s.to_string();
        }
        self.ins(format_args!("trunc i{width} {s} to i64"))
    }

    /// Looks each index up in a table, or in the block of it that the index's own lane is in, if blocks have a
    /// size. An index past the end gives 0.
    fn swizzle(
        &mut self,
        own: T,
        block: Option<u32>,
        (table, t): (&str, T),
        (indices, u): (&str, T),
    ) -> Known<String> {
        let (Ty::Int(_), Ty::Int(int)) = (t.s, u.s) else {
            return self.meaningless(format_args!("a table of {:?} by {:?}", t.s, u.s));
        };
        self.check_scalar(self.unit.types.scalar(own.s), t.s)?;
        let (count, all) = (lanes(own)?, lanes(t)?);
        let size = block.map_or(all, u64::from);
        if block.is_some() && (count != all || size == 0 || count % size != 0) {
            return self.meaningless(format_args!(
                "a table of {all} in blocks of {size} for {count} lanes"
            ));
        }
        if size == all
            && t.ll() == "<16 x i8>"
            && u.ll() == "<16 x i8>"
            && let Some(lookup) = self.unit.target.byte_lookup
        {
            let arguments = [("<16 x i8>", table), ("<16 x i8>", indices)];
            return Ok(self.intrinsic(lookup, "<16 x i8>", &arguments));
        }
        let ((entries, bytes), element) = (self.in_a_row(&[(table, t)])?, ll(t.s));
        let width = int.width().max(64);
        self.each_lane(own, |me, lane| {
            let index = me.lane(indices, u, lane);
            let index = me.widened(int, &index, width);
            let is_inside = me.ins(format_args!("icmp ult i{width} {index}, {size}"));
            // Another entry is read in place of one past the end, and then not used.
            let index = me.ins(format_args!(
                "select i1 {is_inside}, i{width} {index}, i{width} 0"
            ));
            let mut index = me.low_word(width, &index);
            if block.is_some() {
                index = me.ins(format_args!("add i64 {index}, {}", lane / size * size));
            }
            let found = me.entry(&entries, bytes, own, &index);
            Ok(me.ins(format_args!(
                "select i1 {is_inside}, {element} {found}, {element} 0"
            )))
        })
    }

    // ---- Memory

    /// Does something for each active lane, from the first up, with its number and where it is in memory. Nothing
    /// is done for the others, not even with their addresses, since there may be nothing at those.
    fn for_active_lanes(
        &mut self,
        t: T,
        mask: &Mask,
        addresses: Addresses,
        mut each: impl FnMut(&mut Self, u64, &str) -> Known<()>,
    ) -> Known<()> {
        let count = lanes(t)?;
        let i1 = T { s: Ty::Bool, ..t }.wrap("i1");
        let mask = self.mask(mask, count)?;
        let size = self.size(self.unit.types.scalar(t.s))?;
        let (pointers, p) = match addresses {
            Addresses::From(pointer) => self.value(pointer)?,
            Addresses::Scattered(pointers) => self.lanes_of(pointers, Some(count))?,
        };
        let is_scattered = matches!(addresses, Addresses::Scattered(_));
        if !matches!(p.s, Ty::RawPointer | Ty::NonNull) || p.n.is_some() != is_scattered {
            return self.meaningless(format_args!("an access through `{}`", p.ll()));
        }
        for lane in 0..count {
            let is_active = self.ins(format_args!("extractelement {i1} {mask}, i64 {lane}"));
            let (active, next) = (self.new_label(), self.new_label());
            self.line(format_args!(
                "br i1 {is_active}, label %{active}, label %{next}"
            ));
            self.begin(&active);
            let at = if is_scattered {
                self.lane(&pointers, p, lane)
            } else {
                self.moved(&pointers, lane * size)
            };
            each(self, lane, &at)?;
            self.jump(&next);
            self.begin(&next);
        }
        Ok(())
    }

    /// Reads the active lanes, and takes the others from a fallback.
    fn load_lanes(
        &mut self,
        own: T,
        mask: &Mask,
        addresses: Addresses,
        fallback: &Operand,
    ) -> Known<String> {
        let (fallback, t) = self.lanes_of(fallback, own.n)?;
        let c = self.unit.types.scalar(own.s);
        self.check_scalar(c, t.s)?;
        let (count, size, ty) = (lanes(own)?, self.size(c)?, own.ll());
        let home = self.scratch(count * size, size);
        self.line(format_args!(
            "store {ty} {fallback}, ptr {home}, align {size}"
        ));
        self.for_active_lanes(own, mask, addresses, |me, lane, at| {
            let val = me.load(at, c, size)?;
            let to = me.moved(&home, lane * size);
            me.store(&to, &val, size)
        })?;
        Ok(self.ins(format_args!("load {ty}, ptr {home}, align {size}")))
    }

    /// Writes the active lanes of a vector. The target is a `()`.
    fn store_lanes(
        &mut self,
        target: Local,
        mask: &Mask,
        addresses: Addresses,
        source: &Operand,
    ) -> Known<()> {
        let (s, t) = self.value(source)?;
        let c = self.unit.types.scalar(t.s);
        let size = self.size(c)?;
        self.for_active_lanes(t, mask, addresses, |me, lane, at| {
            let v = V::Value(me.lane(&s, t, lane));
            me.store(at, &Val { c, v }, size)
        })?;
        let (c, v) = (self.unit.types.scalar(Ty::Unit), V::Empty);
        self.set(target, Val { c, v })
    }

    // ---- SHA-256, by section 6.2.2 of FIPS 180-4 and the names there

    /// The lanes of a vector that has to be of this many `u32`s.
    fn words_in(&mut self, source: &Operand, count: u64) -> Known<Vec<String>> {
        let (s, t) = self.value(source)?;
        if (t.s, t.n) != (U32, Some(count)) {
            let given = t.ll();
            return self.meaningless(format_args!("SHA-256 of `{given}` for {count} words"));
        }
        Ok((0..count).map(|lane| self.lane(&s, t, lane)).collect())
    }

    fn vector_of_words(&mut self, own: T, words: &[String]) -> Known<String> {
        if (own.s, own.n) != (U32, Some(words.len() as u64)) {
            let (given, count) = (own.ll(), words.len());
            return self.meaningless(format_args!("{count} words of SHA-256 as `{given}`"));
        }
        self.each_lane(own, |_, lane| Ok(words[lane as usize].clone()))
    }

    fn word(&mut self, op: BinaryOp, a: &str, b: &str) -> Known<String> {
        Ok(self.binary(op, T::one(U32), a, b, U32)?.0)
    }

    fn sum_of_words(&mut self, all: &[&str]) -> Known<String> {
        let mut sum = all[0].to_string();
        for next in &all[1..] {
            sum = self.word(BinaryOp::Add(Mode::Wrapping), &sum, next)?;
        }
        Ok(sum)
    }

    /// Three copies of a word that are rotated or shifted to the right, with an exclusive or of all.
    fn sigma(&mut self, x: &str, by: [(BinaryOp, u32); 3]) -> Known<String> {
        let [(first, a), rest @ ..] = by;
        let mut all = self.word(first, x, &a.to_string())?;
        for (op, amount) in rest {
            let next = self.word(op, x, &amount.to_string())?;
            all = self.word(BinaryOp::BitXor, &all, &next)?;
        }
        Ok(all)
    }

    /// Four rounds on the eight working variables, from a to h. Each word is one of the schedule with the
    /// round's constant added.
    fn sha256_rounds(&mut self, mut state: Vec<String>, words: &[String]) -> Known<Vec<String>> {
        use BinaryOp::{BitAnd, BitXor, RotateRight as Rotate};
        for word in words {
            let [a, b, c, d, e, f, g, h] = [0, 1, 2, 3, 4, 5, 6, 7].map(|n: usize| &*state[n]);
            let sigma1 = self.sigma(e, [(Rotate, 6), (Rotate, 11), (Rotate, 25)])?;
            // The same as `(e and f) xor (not e and g)`.
            let differ = self.word(BitXor, f, g)?;
            let chosen = self.word(BitAnd, e, &differ)?;
            let ch = self.word(BitXor, &chosen, g)?;
            let first = self.sum_of_words(&[h, &sigma1, &ch, word])?;
            let sigma0 = self.sigma(a, [(Rotate, 2), (Rotate, 13), (Rotate, 22)])?;
            let (ab, ac, bc) = (
                self.word(BitAnd, a, b)?,
                self.word(BitAnd, a, c)?,
                self.word(BitAnd, b, c)?,
            );
            let maj = self.word(BitXor, &ab, &ac)?;
            let maj = self.word(BitXor, &maj, &bc)?;
            let new_a = self.sum_of_words(&[&first, &sigma0, &maj])?;
            let new_e = self.sum_of_words(&[d, &first])?;
            let kept = [a, b, c, e, f, g].map(str::to_string);
            let [a, b, c, e, f, g] = kept;
            state = vec![new_a, a, b, c, new_e, e, f, g];
        }
        Ok(state)
    }

    /// The four words of the schedule that follow these sixteen.
    fn sha256_schedule(&mut self, words: &[String]) -> Known<Vec<String>> {
        use BinaryOp::{RotateRight as Rotate, Shr};
        let shift = Shr(Mode::Strict);
        let mut all = words.to_vec();
        for t in 16..20 {
            let sigma1 = self.sigma(&all[t - 2], [(Rotate, 17), (Rotate, 19), (shift, 10)])?;
            let sigma0 = self.sigma(&all[t - 15], [(Rotate, 7), (Rotate, 18), (shift, 3)])?;
            let next = self.sum_of_words(&[&sigma1, &all[t - 7], &sigma0, &all[t - 16]])?;
            all.push(next);
        }
        Ok(all.split_off(16))
    }
}
