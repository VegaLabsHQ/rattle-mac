; AArch64 lowers a vector i64 to f32 conversion through f64, rounding twice,
; so the result differs from the single correctly rounded conversion.
; https://github.com/llvm/llvm-project/issues/86711
target triple = "arm64-apple-macosx14.4.0"

define <1 x float> @u1(<1 x i64> %v) {
  %r = uitofp <1 x i64> %v to <1 x float>
  ret <1 x float> %r
}

define <2 x float> @u2(<2 x i64> %v) {
  %r = uitofp <2 x i64> %v to <2 x float>
  ret <2 x float> %r
}

define <2 x float> @s2(<2 x i64> %v) {
  %r = sitofp <2 x i64> %v to <2 x float>
  ret <2 x float> %r
}
