; AArch64 lowering turns llvm.aarch64.neon.fmaxnm into ISD::FMAXNUM, whose constant folding
; does not order -0.0 below +0.0, so fmaxnm(-0.0, +0.0) folds to -0.0.
; https://github.com/llvm/llvm-project/issues/64479
target triple = "arm64-apple-macosx14.4.0"

declare <4 x float> @llvm.aarch64.neon.fmaxnm.v4f32(<4 x float>, <4 x float>)

define void @test(ptr %out) {
  %c = call <4 x float> @llvm.aarch64.neon.fmaxnm.v4f32(<4 x float> <float -0.0, float -0.0, float 0.0, float 0.0>, <4 x float> <float 0.0, float 0.0, float -0.0, float -0.0>)
  store <4 x float> %c, ptr %out, align 4
  ret void
}
