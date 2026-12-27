; GlobalISel on AArch64 lowers funnel shifts of odd widths (i9, i33) wrongly:
; the rotate amount is not reduced correctly modulo the bit width.
; https://github.com/llvm/llvm-project/issues/56664
target triple = "arm64-apple-macosx14.4.0"

declare i9 @llvm.fshr.i9(i9, i9, i9)
declare i33 @llvm.fshr.i33(i33, i33, i33)

define i9 @rotr_zero_shift_guard_swapped(i9 %0, i9 %1) {
  %3 = icmp ne i9 %1, 0
  %4 = call i9 @llvm.fshr.i9(i9 %0, i9 %0, i9 %1)
  %5 = select i1 %3, i9 %4, i9 %0
  ret i9 %5
}

define i33 @f(i33 %0) {
  %2 = call i33 @llvm.fshr.i33(i33 1, i33 1, i33 %0)
  ret i33 %2
}
