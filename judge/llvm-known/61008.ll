; AArch64 GlobalISel: a chain of i1 shifts, extensions and truncations that is
; zero for a false argument is compiled to return 255.
; https://github.com/llvm/llvm-project/issues/61008
target triple = "arm64-apple-macosx14.4.0"

define i64 @f(i1 %0) {
  %2 = shl i1 false, %0
  %3 = sext i1 %2 to i32
  %4 = shl i32 %3, 1
  %5 = trunc i32 %4 to i1
  %6 = select i1 %5, i1 true, i1 false
  %7 = sext i1 %6 to i8
  %8 = zext i8 %7 to i64
  ret i64 %8
}
