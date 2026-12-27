target triple = "arm64-apple-macosx14.4.0"

declare <16 x i8> @f(<16 x i8>, <16 x i8>, <16 x i8>, <16 x i8>, i8)
declare i32 @printf(ptr, ...)
@fmt = private constant [49 x i8] c"%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\0A\00"

define void @run(i8 %v) {
  %r = call <16 x i8> @f(<16 x i8> <i8 0, i8 1, i8 2, i8 3, i8 4, i8 5, i8 6, i8 7, i8 8, i8 9, i8 10, i8 11, i8 12, i8 13, i8 14, i8 15>, <16 x i8> <i8 16, i8 17, i8 18, i8 19, i8 20, i8 21, i8 22, i8 23, i8 24, i8 25, i8 26, i8 27, i8 28, i8 29, i8 30, i8 31>, <16 x i8> <i8 32, i8 33, i8 34, i8 35, i8 36, i8 37, i8 38, i8 39, i8 40, i8 41, i8 42, i8 43, i8 44, i8 45, i8 46, i8 47>, <16 x i8> <i8 48, i8 49, i8 50, i8 51, i8 52, i8 53, i8 54, i8 55, i8 56, i8 57, i8 58, i8 59, i8 60, i8 61, i8 62, i8 63>, i8 %v)
  %e0 = extractelement <16 x i8> %r, i64 0
  %z0 = zext i8 %e0 to i32
  %e1 = extractelement <16 x i8> %r, i64 1
  %z1 = zext i8 %e1 to i32
  %e2 = extractelement <16 x i8> %r, i64 2
  %z2 = zext i8 %e2 to i32
  %e3 = extractelement <16 x i8> %r, i64 3
  %z3 = zext i8 %e3 to i32
  %e4 = extractelement <16 x i8> %r, i64 4
  %z4 = zext i8 %e4 to i32
  %e5 = extractelement <16 x i8> %r, i64 5
  %z5 = zext i8 %e5 to i32
  %e6 = extractelement <16 x i8> %r, i64 6
  %z6 = zext i8 %e6 to i32
  %e7 = extractelement <16 x i8> %r, i64 7
  %z7 = zext i8 %e7 to i32
  %e8 = extractelement <16 x i8> %r, i64 8
  %z8 = zext i8 %e8 to i32
  %e9 = extractelement <16 x i8> %r, i64 9
  %z9 = zext i8 %e9 to i32
  %e10 = extractelement <16 x i8> %r, i64 10
  %z10 = zext i8 %e10 to i32
  %e11 = extractelement <16 x i8> %r, i64 11
  %z11 = zext i8 %e11 to i32
  %e12 = extractelement <16 x i8> %r, i64 12
  %z12 = zext i8 %e12 to i32
  %e13 = extractelement <16 x i8> %r, i64 13
  %z13 = zext i8 %e13 to i32
  %e14 = extractelement <16 x i8> %r, i64 14
  %z14 = zext i8 %e14 to i32
  %e15 = extractelement <16 x i8> %r, i64 15
  %z15 = zext i8 %e15 to i32
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %z0, i32 %z1, i32 %z2, i32 %z3, i32 %z4, i32 %z5, i32 %z6, i32 %z7, i32 %z8, i32 %z9, i32 %z10, i32 %z11, i32 %z12, i32 %z13, i32 %z14, i32 %z15)
  ret void
}

define i32 @main() {
  call void @run(i8 40)
  call void @run(i8 5)
  call void @run(i8 -56)
  ret i32 0
}
