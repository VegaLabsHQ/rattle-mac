; The AArch64 backend (performZExtDeinterleaveShuffleCombine) miscompiles a zext of
; a shuffle that takes lanes from a zero vector: f returns 0 instead of 2 * lane 4.
; https://github.com/llvm/llvm-project/issues/125989
target triple = "arm64-apple-macosx14.4.0"

define i16 @f(<8 x i16> %0) {
  %2 = shufflevector <8 x i16> %0, <8 x i16> zeroinitializer, <8 x i32> <i32 4, i32 5, i32 6, i32 7, i32 9, i32 7, i32 5, i32 3>
  %3 = zext <8 x i16> %2 to <8 x i64>
  %new0 = add <8 x i64> %3, %3
  %last = trunc <8 x i64> %new0 to <8 x i16>
  %4 = extractelement <8 x i16> %last, i32 0
  ret i16 %4
}
