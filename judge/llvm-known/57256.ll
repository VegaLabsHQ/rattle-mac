; GlobalISel (AArch64PostLegalizerCombiner) folds a funnel shift with an undef amount
; to an arbitrary value, although only fshl(1, 2, s) for some s is allowed:
; a single set bit, or 0x80000001.
; https://github.com/llvm/llvm-project/issues/57256
target triple = "arm64-apple-macosx14.4.0"

declare i32 @llvm.fshl.i32(i32, i32, i32)

define i32 @fshl_scalar_undef_shamt() {
  %1 = call i32 @llvm.fshl.i32(i32 1, i32 2, i32 undef)
  ret i32 %1
}
