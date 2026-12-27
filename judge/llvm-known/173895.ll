; At -O0 the AArch64 backend does not zero-extend an i8 extracted from a vector,
; so an unsigned byte above 127 compares as negative.
; https://github.com/llvm/llvm-project/issues/173895
target triple = "arm64-apple-macosx14.4.0"

define <4 x i16> @backsmith_pure_4(<8 x i8> %v) {
entry:
  %neg = sub <8 x i8> zeroinitializer, %v
  %e = extractelement <8 x i8> %neg, i32 0
  %conv = zext i8 %e to i32
  %cmp = icmp sge i32 %conv, 0
  br i1 %cmp, label %land.rhs, label %land.end

land.rhs:
  br label %land.end

land.end:
  %a = phi i1 [ false, %entry ], [ true, %land.rhs ]
  %ext = zext i1 %a to i32
  %t = trunc i32 %ext to i8
  %ins = insertelement <8 x i8> zeroinitializer, i8 %t, i32 0
  %r = bitcast <8 x i8> %ins to <4 x i16>
  ret <4 x i16> %r
}
