target triple = "arm64-apple-macosx14.4.0"

declare preserve_nonecc i32 @F1(i32, ...)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %r0 = call preserve_nonecc i32 (i32, ...) @F1(i32 1, i32 42)
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i32 %r0)
  %r1 = call preserve_nonecc i32 (i32, ...) @F1(i32 7, i32 -123456)
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i32 %r1)
  ret i32 0
}
