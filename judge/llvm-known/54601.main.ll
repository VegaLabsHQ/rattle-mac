target triple = "arm64-apple-macosx14.4.0"

declare <4 x i16> @f(<4 x float>)
declare i32 @printf(ptr, ...)
@line = private constant [13 x i8] c"%d %d %d %d\0A\00"

define internal void @show(<4 x i16> %v) {
  %a = extractelement <4 x i16> %v, i32 0
  %b = extractelement <4 x i16> %v, i32 1
  %c = extractelement <4 x i16> %v, i32 2
  %d = extractelement <4 x i16> %v, i32 3
  %as = sext i16 %a to i32
  %bs = sext i16 %b to i32
  %cs = sext i16 %c to i32
  %ds = sext i16 %d to i32
  %p = call i32 (ptr, ...) @printf(ptr @line, i32 %as, i32 %bs, i32 %cs, i32 %ds)
  ret void
}

define i32 @main() {
  %a = call <4 x i16> @f(<4 x float> <float 0.5, float 2.0, float -2.0, float -0.25>)
  call void @show(<4 x i16> %a)
  %b = call <4 x i16> @f(<4 x float> <float 1.0, float -1.0, float 100.0, float 0.0>)
  call void @show(<4 x i16> %b)
  ret i32 0
}
