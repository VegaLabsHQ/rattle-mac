target triple = "arm64-apple-macosx14.4.0"

declare i16 @f(<8 x i16>)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%llu\0A\00"

define i32 @main() {
  %r0 = call i16 @f(<8 x i16> <i16 0, i16 3, i16 3, i16 3, i16 1, i16 3, i16 3, i16 3>)
  %z0 = zext i16 %r0 to i64
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i64 %z0)
  %r1 = call i16 @f(<8 x i16> <i16 11, i16 12, i16 13, i16 14, i16 40000, i16 16, i16 17, i16 18>)
  %z1 = zext i16 %r1 to i64
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i64 %z1)
  ret i32 0
}
