target triple = "arm64-apple-macosx14.4.0"

declare i2 @f(i2)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%u\0A\00"

define i32 @main() {
  %r0 = call i2 @f(i2 -1)
  %z0 = zext i2 %r0 to i32
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i32 %z0)
  %r1 = call i2 @f(i2 1)
  %z1 = zext i2 %r1 to i32
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i32 %z1)
  ret i32 0
}
