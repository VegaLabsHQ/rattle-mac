; AArch64 trySQDMULHCombine widens a <2 x i16> saturating Q15 multiply to 32-bit
; lanes and emits sqdmulh there, which computes (a * b) >> 31.
; https://github.com/llvm/llvm-project/issues/246969
target triple = "arm64-apple-macosx14.4.0"

define <2 x i16> @q15mul_v2i16(<2 x i16> %a, <2 x i16> %b) {
  %xa = sext <2 x i16> %a to <2 x i32>
  %xb = sext <2 x i16> %b to <2 x i32>
  %m = mul nsw <2 x i32> %xa, %xb
  %s = ashr <2 x i32> %m, splat (i32 15)
  %c = call <2 x i32> @llvm.smin.v2i32(<2 x i32> %s, <2 x i32> splat (i32 32767))
  %t = trunc <2 x i32> %c to <2 x i16>
  ret <2 x i16> %t
}

declare <2 x i32> @llvm.smin.v2i32(<2 x i32>, <2 x i32>)
