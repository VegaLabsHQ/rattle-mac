; The AArch64 backend turns freeze of poison into IMPLICIT_DEF, so different
; uses of the frozen value can see different register contents.
; https://github.com/llvm/llvm-project/issues/60429
target triple = "arm64-apple-macosx14.4.0"

declare i32 @llvm.fshr.i32(i32, i32, i32)

define i8 @f(i32 %0) {
  %2 = freeze i32 poison
  %3 = call i32 @llvm.fshr.i32(i32 1, i32 %0, i32 %2)
  %4 = trunc i32 %3 to i8
  ret i8 %4
}

define i32 @g() {
  %1 = freeze i32 poison
  %2 = urem i32 %1, 1348415390
  ret i32 %2
}
