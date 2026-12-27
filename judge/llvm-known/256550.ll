; AArch64 GlobalISel lowers vector smul.with.overflow with a sign shift of
; (total vector bits - 1) instead of (element bits - 1) and reports false overflows.
; https://github.com/llvm/llvm-project/issues/256550
target triple = "arm64-apple-macosx14.4.0"

define i1 @any_overflow_v3i64(ptr %pa, ptr %pb) {
  %a = load <3 x i64>, ptr %pa
  %b = load <3 x i64>, ptr %pb
  %r = call { <3 x i64>, <3 x i1> } @llvm.smul.with.overflow.v3i64(<3 x i64> %a, <3 x i64> %b)
  %o = extractvalue { <3 x i64>, <3 x i1> } %r, 1
  %any = call i1 @llvm.vector.reduce.or.v3i1(<3 x i1> %o)
  ret i1 %any
}

declare { <3 x i64>, <3 x i1> } @llvm.smul.with.overflow.v3i64(<3 x i64>, <3 x i64>)
declare i1 @llvm.vector.reduce.or.v3i1(<3 x i1>)

define i1 @any_overflow_v6i32(ptr %pa, ptr %pb) {
  %a = load <6 x i32>, ptr %pa
  %b = load <6 x i32>, ptr %pb
  %r = call { <6 x i32>, <6 x i1> } @llvm.smul.with.overflow.v6i32(<6 x i32> %a, <6 x i32> %b)
  %o = extractvalue { <6 x i32>, <6 x i1> } %r, 1
  %any = call i1 @llvm.vector.reduce.or.v6i1(<6 x i1> %o)
  ret i1 %any
}

declare { <6 x i32>, <6 x i1> } @llvm.smul.with.overflow.v6i32(<6 x i32>, <6 x i32>)
declare i1 @llvm.vector.reduce.or.v6i1(<6 x i1>)

define i1 @any_overflow_v4i64(ptr %pa, ptr %pb) {
  %a = load <4 x i64>, ptr %pa
  %b = load <4 x i64>, ptr %pb
  %r = call { <4 x i64>, <4 x i1> } @llvm.smul.with.overflow.v4i64(<4 x i64> %a, <4 x i64> %b)
  %o = extractvalue { <4 x i64>, <4 x i1> } %r, 1
  %any = call i1 @llvm.vector.reduce.or.v4i1(<4 x i1> %o)
  ret i1 %any
}

declare { <4 x i64>, <4 x i1> } @llvm.smul.with.overflow.v4i64(<4 x i64>, <4 x i64>)
declare i1 @llvm.vector.reduce.or.v4i1(<4 x i1>)

define i1 @any_overflow_v8i32(ptr %pa, ptr %pb) {
  %a = load <8 x i32>, ptr %pa
  %b = load <8 x i32>, ptr %pb
  %r = call { <8 x i32>, <8 x i1> } @llvm.smul.with.overflow.v8i32(<8 x i32> %a, <8 x i32> %b)
  %o = extractvalue { <8 x i32>, <8 x i1> } %r, 1
  %any = call i1 @llvm.vector.reduce.or.v8i1(<8 x i1> %o)
  ret i1 %any
}

declare { <8 x i32>, <8 x i1> } @llvm.smul.with.overflow.v8i32(<8 x i32>, <8 x i32>)
declare i1 @llvm.vector.reduce.or.v8i1(<8 x i1>)

define i1 @any_overflow_v16i16(ptr %pa, ptr %pb) {
  %a = load <16 x i16>, ptr %pa
  %b = load <16 x i16>, ptr %pb
  %r = call { <16 x i16>, <16 x i1> } @llvm.smul.with.overflow.v16i16(<16 x i16> %a, <16 x i16> %b)
  %o = extractvalue { <16 x i16>, <16 x i1> } %r, 1
  %any = call i1 @llvm.vector.reduce.or.v16i1(<16 x i1> %o)
  ret i1 %any
}

declare { <16 x i16>, <16 x i1> } @llvm.smul.with.overflow.v16i16(<16 x i16>, <16 x i16>)
declare i1 @llvm.vector.reduce.or.v16i1(<16 x i1>)
