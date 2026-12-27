; AArch64 GlobalISel drops the trunc/zext around a freeze and divides the whole
; 64-bit register in the urem, so the upper half of the argument leaks into the result.
; https://github.com/llvm/llvm-project/issues/58431
target triple = "arm64-apple-macosx14.4.0"

define i32 @f(i64 %0) {
  %2 = trunc i64 %0 to i32
  %3 = freeze i32 %2
  %4 = zext i32 %3 to i64
  %5 = urem i64 %4, 10
  %6 = trunc i64 %5 to i32
  ret i32 %6
}
