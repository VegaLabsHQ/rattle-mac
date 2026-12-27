target triple = "arm64-apple-macosx14.4.0"

declare i1 @f(i1)
declare i32 @printf(ptr, ...)
@fmt = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %a = call i1 @f(i1 false)
  %az = zext i1 %a to i32
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %az)
  %b = call i1 @f(i1 true)
  %bz = zext i1 %b to i32
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %bz)
  ret i32 0
}
