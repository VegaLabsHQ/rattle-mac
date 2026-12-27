target triple = "arm64-apple-macosx14.4.0"

declare <16 x i1> @do_stuff(<16 x i8>)
declare <8 x i1> @lanes16(<8 x i16>)
declare <4 x i1> @lanes32(<4 x i32>)
declare i32 @printf(ptr, ...)
@d = private constant [4 x i8] c"%d \00"
@nl = private constant [2 x i8] c"\0A\00"

define void @p_do_stuff(<16 x i8> %x) {
  %r = call <16 x i1> @do_stuff(<16 x i8> %x)
  %e0 = extractelement <16 x i1> %r, i32 0
  %z0 = zext i1 %e0 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z0)
  %e1 = extractelement <16 x i1> %r, i32 1
  %z1 = zext i1 %e1 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z1)
  %e2 = extractelement <16 x i1> %r, i32 2
  %z2 = zext i1 %e2 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z2)
  %e3 = extractelement <16 x i1> %r, i32 3
  %z3 = zext i1 %e3 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z3)
  %e4 = extractelement <16 x i1> %r, i32 4
  %z4 = zext i1 %e4 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z4)
  %e5 = extractelement <16 x i1> %r, i32 5
  %z5 = zext i1 %e5 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z5)
  %e6 = extractelement <16 x i1> %r, i32 6
  %z6 = zext i1 %e6 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z6)
  %e7 = extractelement <16 x i1> %r, i32 7
  %z7 = zext i1 %e7 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z7)
  %e8 = extractelement <16 x i1> %r, i32 8
  %z8 = zext i1 %e8 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z8)
  %e9 = extractelement <16 x i1> %r, i32 9
  %z9 = zext i1 %e9 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z9)
  %e10 = extractelement <16 x i1> %r, i32 10
  %z10 = zext i1 %e10 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z10)
  %e11 = extractelement <16 x i1> %r, i32 11
  %z11 = zext i1 %e11 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z11)
  %e12 = extractelement <16 x i1> %r, i32 12
  %z12 = zext i1 %e12 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z12)
  %e13 = extractelement <16 x i1> %r, i32 13
  %z13 = zext i1 %e13 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z13)
  %e14 = extractelement <16 x i1> %r, i32 14
  %z14 = zext i1 %e14 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z14)
  %e15 = extractelement <16 x i1> %r, i32 15
  %z15 = zext i1 %e15 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z15)
  call i32 (ptr, ...) @printf(ptr @nl)
  ret void
}

define void @p_lanes16(<8 x i16> %x) {
  %r = call <8 x i1> @lanes16(<8 x i16> %x)
  %e0 = extractelement <8 x i1> %r, i32 0
  %z0 = zext i1 %e0 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z0)
  %e1 = extractelement <8 x i1> %r, i32 1
  %z1 = zext i1 %e1 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z1)
  %e2 = extractelement <8 x i1> %r, i32 2
  %z2 = zext i1 %e2 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z2)
  %e3 = extractelement <8 x i1> %r, i32 3
  %z3 = zext i1 %e3 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z3)
  %e4 = extractelement <8 x i1> %r, i32 4
  %z4 = zext i1 %e4 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z4)
  %e5 = extractelement <8 x i1> %r, i32 5
  %z5 = zext i1 %e5 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z5)
  %e6 = extractelement <8 x i1> %r, i32 6
  %z6 = zext i1 %e6 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z6)
  %e7 = extractelement <8 x i1> %r, i32 7
  %z7 = zext i1 %e7 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z7)
  call i32 (ptr, ...) @printf(ptr @nl)
  ret void
}

define void @p_lanes32(<4 x i32> %x) {
  %r = call <4 x i1> @lanes32(<4 x i32> %x)
  %e0 = extractelement <4 x i1> %r, i32 0
  %z0 = zext i1 %e0 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z0)
  %e1 = extractelement <4 x i1> %r, i32 1
  %z1 = zext i1 %e1 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z1)
  %e2 = extractelement <4 x i1> %r, i32 2
  %z2 = zext i1 %e2 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z2)
  %e3 = extractelement <4 x i1> %r, i32 3
  %z3 = zext i1 %e3 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z3)
  call i32 (ptr, ...) @printf(ptr @nl)
  ret void
}

define i32 @main() {
  call void @p_do_stuff(<16 x i8> <i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0>)
  call void @p_do_stuff(<16 x i8> <i8 -1, i8 0, i8 1, i8 2, i8 -1, i8 0, i8 1, i8 2, i8 -1, i8 0, i8 1, i8 2, i8 -1, i8 0, i8 1, i8 2>)
  call void @p_do_stuff(<16 x i8> <i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1, i8 1>)
  call void @p_lanes16(<8 x i16> <i16 0, i16 0, i16 0, i16 0, i16 0, i16 0, i16 0, i16 0>)
  call void @p_lanes16(<8 x i16> <i16 -1, i16 0, i16 1, i16 2, i16 -1, i16 0, i16 1, i16 2>)
  call void @p_lanes16(<8 x i16> <i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1>)
  call void @p_lanes32(<4 x i32> <i32 0, i32 0, i32 0, i32 0>)
  call void @p_lanes32(<4 x i32> <i32 -1, i32 0, i32 1, i32 2>)
  call void @p_lanes32(<4 x i32> <i32 16843008, i32 16843009, i32 1, i32 0>)
  ret i32 0
}
