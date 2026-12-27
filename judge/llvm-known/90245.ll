; AArch64 GlobalISel combiner treats sub and sub nsw as the same value and folds
; select false, sub nsw, sub to the poison-generating one.
; https://github.com/llvm/llvm-project/issues/90245
target triple = "arm64-apple-macosx14.4.0"

define i32 @f(i32 %0, i32 %1) {
  %3 = sub i32 %1, %0
  %4 = sub nsw i32 %1, %0
  %5 = select i1 false, i32 %4, i32 %3
  %6 = icmp sgt i32 %5, 0
  %7 = select i1 %6, i32 0, i32 1
  ret i32 %7
}
