target triple = "arm64-apple-macosx14.4.0"

declare i16 @f(<8 x i16>)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%u\0A\00"

define i32 @main() {
  %r0 = call i16 @f(<8 x i16> <i16 0, i16 3, i16 3, i16 3, i16 1, i16 3, i16 3, i16 3>)
  %z0 = zext i16 %r0 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z0)
  %r1 = call i16 @f(<8 x i16> <i16 5, i16 6, i16 7, i16 8, i16 9, i16 10, i16 11, i16 12>)
  %z1 = zext i16 %r1 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z1)
  %r2 = call i16 @f(<8 x i16> <i16 1, i16 2, i16 3, i16 4, i16 -25536, i16 6, i16 7, i16 8>)
  %z2 = zext i16 %r2 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z2)
  ret i32 0
}
