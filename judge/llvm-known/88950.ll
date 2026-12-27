; The AArch64 MachineCombiner reassociates add/sub and keeps the nsw flag, then
; a later compare removal drops a needed cmp, so sshl.sat saturates the wrong way.
; https://github.com/llvm/llvm-project/issues/88950
target triple = "arm64-apple-macosx14.4.0"

declare i64 @llvm.sshl.sat.i64(i64, i64)

define i64 @f(i64 %0, i64 %1, i64 %2) {
  %4 = or i64 %0, 1
  %5 = add i64 %4, %0
  %6 = sub nsw i64 %1, %5
  %7 = call i64 @llvm.sshl.sat.i64(i64 %6, i64 1)
  ret i64 %7
}
