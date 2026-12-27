target triple = "arm64-apple-macosx14.4.0"

declare i32 @f(i32, i32)
declare i32 @g(i32, i32)
declare i32 @h(i32, i32)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%llu\0A\00"

define i32 @main() {
  %r0 = call i32 @f(i32 1, i32 0)
  %z0 = zext i32 %r0 to i64
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i64 %z0)
  %r1 = call i32 @f(i32 15, i32 1)
  %z1 = zext i32 %r1 to i64
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i64 %z1)
  %r2 = call i32 @g(i32 2, i32 0)
  %z2 = zext i32 %r2 to i64
  %p2 = call i32 (ptr, ...) @printf(ptr @line, i64 %z2)
  %r3 = call i32 @g(i32 255, i32 1)
  %z3 = zext i32 %r3 to i64
  %p3 = call i32 (ptr, ...) @printf(ptr @line, i64 %z3)
  %r4 = call i32 @h(i32 1, i32 0)
  %z4 = zext i32 %r4 to i64
  %p4 = call i32 (ptr, ...) @printf(ptr @line, i64 %z4)
  %r5 = call i32 @h(i32 0, i32 5)
  %z5 = zext i32 %r5 to i64
  %p5 = call i32 (ptr, ...) @printf(ptr @line, i64 %z5)
  ret i32 0
}
