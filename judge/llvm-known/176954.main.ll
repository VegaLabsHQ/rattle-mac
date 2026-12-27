target triple = "arm64-apple-macosx14.4.0"

declare i32 @count(ptr, <2 x i32>)
declare i32 @printf(ptr, ...)
@b0 = global [16 x i8] [i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1], align 16
@b1 = global [16 x i8] [i8 0, i8 1, i8 2, i8 3, i8 4, i8 5, i8 6, i8 7, i8 8, i8 9, i8 10, i8 11, i8 12, i8 13, i8 14, i8 15], align 16
@b2 = global [16 x i8] [i8 -16, i8 -15, i8 -14, i8 -13, i8 -12, i8 -11, i8 -10, i8 -9, i8 -8, i8 -7, i8 -6, i8 -5, i8 -4, i8 -3, i8 -2, i8 -1], align 16
@b3 = global [16 x i8] [i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 9, i8 9, i8 9, i8 9, i8 9, i8 9, i8 9, i8 9], align 16
@d = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %r0 = call i32 @count(ptr @b0, <2 x i32> <i32 0, i32 0>)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r0)
  %r1 = call i32 @count(ptr @b1, <2 x i32> <i32 100, i32 1000>)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r1)
  %r2 = call i32 @count(ptr @b2, <2 x i32> <i32 0, i32 0>)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r2)
  %r3 = call i32 @count(ptr @b3, <2 x i32> <i32 5, i32 7>)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r3)
  ret i32 0
}
