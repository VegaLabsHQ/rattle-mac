target triple = "arm64-apple-macosx14.4.0"

declare i64 @i(i8 signext)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%llu\0A\00"

define i32 @main() {
  %r0 = call i64 @i(i8 signext -127)
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i64 %r0)
  %r1 = call i64 @i(i8 signext -1)
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i64 %r1)
  %r2 = call i64 @i(i8 signext 0)
  %p2 = call i32 (ptr, ...) @printf(ptr @line, i64 %r2)
  %r3 = call i64 @i(i8 signext 5)
  %p3 = call i32 (ptr, ...) @printf(ptr @line, i64 %r3)
  %r4 = call i64 @i(i8 signext 127)
  %p4 = call i32 (ptr, ...) @printf(ptr @line, i64 %r4)
  ret i32 0
}
