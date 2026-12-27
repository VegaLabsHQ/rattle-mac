; DAGCombine turns a clamp of fptosi(x * 32768) into a fixed-point fcvtzs followed
; by xtn instead of sqxtn, so the saturation to i16 is lost.
; https://github.com/llvm/llvm-project/issues/54601
target triple = "arm64-apple-macosx14.4.0"

define <4 x i16> @f(<4 x float> %x) {
  %m = fmul <4 x float> %x, <float 32768.0, float 32768.0, float 32768.0, float 32768.0>
  %n = fptosi <4 x float> %m to <4 x i32>
  %lo = call <4 x i32> @llvm.smax.v4i32(<4 x i32> %n, <4 x i32> <i32 -32768, i32 -32768, i32 -32768, i32 -32768>)
  %hi = call <4 x i32> @llvm.smin.v4i32(<4 x i32> %lo, <4 x i32> <i32 32767, i32 32767, i32 32767, i32 32767>)
  %t = trunc <4 x i32> %hi to <4 x i16>
  ret <4 x i16> %t
}

declare <4 x i32> @llvm.smax.v4i32(<4 x i32>, <4 x i32>)
declare <4 x i32> @llvm.smin.v4i32(<4 x i32>, <4 x i32>)
