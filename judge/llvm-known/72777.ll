; AArch64 MachineCombiner: reassociating two adds keeps the nsw flag on the new
; add, and the peephole optimizer then folds the compare with zero into ADDS, so
; llvm.sshl.sat.i64 saturates to the wrong limit.
; https://github.com/llvm/llvm-project/issues/72777
target triple = "arm64-apple-macosx14.4.0"

define i64 @f(i64 %0, i64 %1) {
  %3 = or i64 1, %1
  %4 = add i64 %3, %0
  %5 = add nsw i64 %4, %0
  %6 = call i64 @llvm.sshl.sat.i64(i64 %5, i64 1)
  ret i64 %6
}

declare i64 @llvm.sshl.sat.i64(i64, i64)
