target triple = "arm64-apple-macosx14.4.0"

declare i7 @f(i7, i7, i6)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%llu\0A\00"

define i32 @main() {
  %r0 = call i7 @f(i7 8, i7 0, i6 39)
  %z0 = zext i7 %r0 to i64
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i64 %z0)
  %r1 = call i7 @f(i7 1, i7 64, i6 1)
  %z1 = zext i7 %r1 to i64
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i64 %z1)
  %r2 = call i7 @f(i7 100, i7 27, i6 33)
  %z2 = zext i7 %r2 to i64
  %p2 = call i32 (ptr, ...) @printf(ptr @line, i64 %z2)
  %r3 = call i7 @f(i7 5, i7 127, i6 0)
  %z3 = zext i7 %r3 to i64
  %p3 = call i32 (ptr, ...) @printf(ptr @line, i64 %z3)
  ret i32 0
}
