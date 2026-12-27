target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(i1)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%llu\0A\00"

define i32 @main() {
  %r = call i64 @f(i1 false)
  call i32 (ptr, ...) @printf(ptr @line, i64 %r)
  ret i32 0
}
