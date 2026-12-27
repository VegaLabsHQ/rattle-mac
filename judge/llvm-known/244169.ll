; AArch64 tryToConvertShuffleOfTbl2ToTbl4 merges two tbl2 into one tbl4 without
; keeping out-of-range indices out of range.
; https://github.com/llvm/llvm-project/issues/244169
target triple = "arm64-apple-macosx14.4.0"

define <16 x i8> @f(<16 x i8> %a, <16 x i8> %b, <16 x i8> %c, <16 x i8> %d, i8 %v) {
  %ins = insertelement <16 x i8> poison, i8 %v, i64 0
  %m1 = shufflevector <16 x i8> %ins, <16 x i8> poison, <16 x i32> zeroinitializer
  %t1 = call <16 x i8> @llvm.aarch64.neon.tbl2.v16i8(<16 x i8> %a, <16 x i8> %b, <16 x i8> %m1)
  %t2 = call <16 x i8> @llvm.aarch64.neon.tbl2.v16i8(<16 x i8> %c, <16 x i8> %d, <16 x i8> <i8 0, i8 4, i8 8, i8 12, i8 16, i8 20, i8 24, i8 -1, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0>)
  %r = shufflevector <16 x i8> %t1, <16 x i8> %t2, <16 x i32> <i32 0, i32 1, i32 2, i32 3, i32 4, i32 5, i32 6, i32 7, i32 16, i32 17, i32 18, i32 19, i32 20, i32 21, i32 22, i32 23>
  ret <16 x i8> %r
}

declare <16 x i8> @llvm.aarch64.neon.tbl2.v16i8(<16 x i8>, <16 x i8>, <16 x i8>)
