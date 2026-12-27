target triple = "arm64-apple-macosx14.4.0"

declare i1 @f()
declare i32 @printf(ptr, ...)
@fmt = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %r = call i1 @f()
  %z = zext i1 %r to i32
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %z)
  ret i32 0
}
