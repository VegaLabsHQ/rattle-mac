target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(i64, i64, i64)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%lld\0A\00"

define i32 @main() {
  %a = call i64 @f(i64 6754835802190544896, i64 0, i64 0)
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i64 %a)
  %b = call i64 @f(i64 1, i64 10, i64 0)
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i64 %b)
  %c = call i64 @f(i64 0, i64 -6000000000000000000, i64 0)
  %p2 = call i32 (ptr, ...) @printf(ptr @line, i64 %c)
  ret i32 0
}
