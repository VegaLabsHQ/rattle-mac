target triple = "arm64-apple-macosx14.4.0"

declare <1 x float> @u1(<1 x i64>)
declare <2 x float> @u2(<2 x i64>)
declare <2 x float> @s2(<2 x i64>)
declare i32 @printf(ptr, ...)
@f1 = private constant [4 x i8] c"%x\0A\00"
@f2 = private constant [7 x i8] c"%x %x\0A\00"

define void @show(<2 x float> %v) {
  %b = bitcast <2 x float> %v to <2 x i32>
  %a = extractelement <2 x i32> %b, i64 0
  %c = extractelement <2 x i32> %b, i64 1
  call i32 (ptr, ...) @printf(ptr @f2, i32 %a, i32 %c)
  ret void
}

define i32 @main() {
  ; 0xffffff7fffffffff
  %x = call <1 x float> @u1(<1 x i64> <i64 -549755813889>)
  %xb = bitcast <1 x float> %x to i32
  call i32 (ptr, ...) @printf(ptr @f1, i32 %xb)
  %y = call <2 x float> @u2(<2 x i64> <i64 -549755813889, i64 3>)
  call void @show(<2 x float> %y)
  ; 0x7fffffbfffffffff and its negation
  %z = call <2 x float> @s2(<2 x i64> <i64 9223371761976868863, i64 -9223371761976868863>)
  call void @show(<2 x float> %z)
  ret i32 0
}
