target triple = "arm64-apple-macosx14.4.0"

declare i1 @f(i64)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %r0 = call i1 @f(i64 0)
  %z0 = zext i1 %r0 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z0)
  %r1 = call i1 @f(i64 -6)
  %z1 = zext i1 %r1 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z1)
  %r2 = call i1 @f(i64 -4)
  %z2 = zext i1 %r2 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z2)
  %r3 = call i1 @f(i64 -3)
  %z3 = zext i1 %r3 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z3)
  %r4 = call i1 @f(i64 3)
  %z4 = zext i1 %r4 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z4)
  %r5 = call i1 @f(i64 4)
  %z5 = zext i1 %r5 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z5)
  %r6 = call i1 @f(i64 100)
  %z6 = zext i1 %r6 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z6)
  ret i32 0
}
