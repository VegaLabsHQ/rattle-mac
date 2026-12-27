target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(i64, i64)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%lld\0A\00"

define i32 @main() {
  %v1 = call i64 @f(i64 -4611686018427387909, i64 12)
  call i32 (ptr, ...) @printf(ptr @line, i64 %v1)
  %v2 = call i64 @f(i64 1, i64 2)
  call i32 (ptr, ...) @printf(ptr @line, i64 %v2)
  %v3 = call i64 @f(i64 1000, i64 -20)
  call i32 (ptr, ...) @printf(ptr @line, i64 %v3)
  ret i32 0
}
