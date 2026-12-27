target triple = "arm64-apple-macosx14.4.0"

declare <4 x i16> @backsmith_pure_4(<8 x i8>)
declare i32 @printf(ptr, ...)
@d = private constant [13 x i8] c"%d %d %d %d\0A\00"

define void @p(<8 x i8> %v) {
  %r = call <4 x i16> @backsmith_pure_4(<8 x i8> %v)
  %w = zext <4 x i16> %r to <4 x i32>
  %a = extractelement <4 x i32> %w, i32 0
  %b = extractelement <4 x i32> %w, i32 1
  %c = extractelement <4 x i32> %w, i32 2
  %d = extractelement <4 x i32> %w, i32 3
  call i32 (ptr, ...) @printf(ptr @d, i32 %a, i32 %b, i32 %c, i32 %d)
  ret void
}

define i32 @main() {
  call void @p(<8 x i8> <i8 2, i8 8, i8 4, i8 9, i8 0, i8 0, i8 0, i8 0>)
  call void @p(<8 x i8> <i8 -2, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0>)
  ret i32 0
}
