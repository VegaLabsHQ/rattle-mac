target triple = "arm64-apple-macosx14.4.0"

declare i32 @f(i32, i32)
declare i32 @printf(ptr, ...)
@fmt = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %a = call i32 @f(i32 14, i32 -2147483647)
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %a)
  %b = call i32 @f(i32 5, i32 1)
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %b)
  ret i32 0
}
