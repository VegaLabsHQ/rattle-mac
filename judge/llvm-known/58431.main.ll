target triple = "arm64-apple-macosx14.4.0"

declare i32 @f(i64)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%u\0A\00"

define i32 @main() {
  %r0 = call i32 @f(i64 -6317093110085054176)
  call i32 (ptr, ...) @printf(ptr @line, i32 %r0)
  %r1 = call i32 @f(i64 1234567)
  call i32 (ptr, ...) @printf(ptr @line, i32 %r1)
  %r2 = call i32 @f(i64 -4294967289)
  call i32 (ptr, ...) @printf(ptr @line, i32 %r2)
  ret i32 0
}
