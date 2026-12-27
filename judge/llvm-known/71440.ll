; The AArch64 GlobalISel pre-legalizer combiner folds udiv i2 1, (sext i1 true)
; into an undefined value; the quotient 1 / 3 is 0.
; https://github.com/llvm/llvm-project/issues/71440
target triple = "arm64-apple-macosx14.4.0"

define i2 @f(i2 %0) {
  %2 = sext i1 true to i2
  %3 = udiv i2 1, %2
  ret i2 %3
}
