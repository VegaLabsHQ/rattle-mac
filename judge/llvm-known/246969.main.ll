target triple = "arm64-apple-macosx14.4.0"

declare <2 x i16> @q15mul_v2i16(<2 x i16>, <2 x i16>)
declare i32 @printf(ptr, ...)
@fmt = private constant [7 x i8] c"%d %d\0A\00"

define void @run(<2 x i16> %a, <2 x i16> %b) {
  %r = call <2 x i16> @q15mul_v2i16(<2 x i16> %a, <2 x i16> %b)
  %x = extractelement <2 x i16> %r, i64 0
  %y = extractelement <2 x i16> %r, i64 1
  %xs = sext i16 %x to i32
  %ys = sext i16 %y to i32
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %xs, i32 %ys)
  ret void
}

define i32 @main() {
  call void @run(<2 x i16> <i16 -32768, i16 32767>, <2 x i16> <i16 -32768, i16 32767>)
  call void @run(<2 x i16> <i16 12345, i16 -20000>, <2 x i16> <i16 23456, i16 30000>)
  ret i32 0
}
