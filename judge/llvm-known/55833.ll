; AArch64 instruction selection turns this into one sbfx and drops the zero extension:
; the bitfield extract selection conflicts with the isDef32 assumption of the zext patterns.
; https://github.com/llvm/llvm-project/issues/55833
target triple = "arm64-apple-macosx14.4.0"

define i64 @f(i64 %0) {
  %2 = lshr i64 %0, 32
  %3 = shl i64 %2, 16
  %4 = trunc i64 %3 to i32
  %5 = ashr exact i32 %4, 16
  %6 = zext i32 %5 to i64
  ret i64 %6
}
