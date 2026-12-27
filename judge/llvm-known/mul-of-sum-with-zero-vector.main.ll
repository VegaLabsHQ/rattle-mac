target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(i64)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%lld\0A\00"

define i32 @main() {
  %a = call i64 @f(i64 3)
  %x = call i32 (ptr, ...) @printf(ptr @line, i64 %a)
  ret i32 0
}
