target triple = "arm64-apple-macosx14.4.0"

declare i32 @f(ptr)
declare i32 @printf(ptr, ...)
@b0 = global [4 x i8] [i8 1, i8 2, i8 3, i8 4], align 8
@b1 = global [4 x i8] [i8 -1, i8 -1, i8 -1, i8 -1], align 8
@b2 = global [4 x i8] [i8 -56, i8 0, i8 -128, i8 7], align 8
@d = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %r0 = call i32 @f(ptr @b0)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r0)
  %r1 = call i32 @f(ptr @b1)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r1)
  %r2 = call i32 @f(ptr @b2)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r2)
  ret i32 0
}
