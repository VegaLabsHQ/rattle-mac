target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(i32 signext)
declare i32 @g(i32 signext)
declare i32 @printf(ptr, ...)
@line = private constant [9 x i8] c"%lld %d\0A\00"

define void @ext() {
  ret void
}

define i32 @main() {
  %a0 = call i64 @f(i32 signext -1)
  %b0 = call i32 @g(i32 signext -1)
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i64 %a0, i32 %b0)
  %a1 = call i64 @f(i32 signext -2147483648)
  %b1 = call i32 @g(i32 signext -2147483648)
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i64 %a1, i32 %b1)
  %a2 = call i64 @f(i32 signext 5)
  %b2 = call i32 @g(i32 signext 5)
  %p2 = call i32 (ptr, ...) @printf(ptr @line, i64 %a2, i32 %b2)
  ret i32 0
}
