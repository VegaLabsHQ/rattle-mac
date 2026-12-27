; The memory operand of st2lane claims a 16 byte access to a 2 byte alloca, so
; alias analysis lets the post-RA scheduler move a load of the alloca above the st2.
; The function returns 0 when both stored bytes read back correctly.
; https://github.com/llvm/llvm-project/issues/64696
target triple = "arm64-apple-macosx14.4.0"

define i32 @test_vst2_lane_u8(ptr %data) {
entry:
  %temp = alloca [2 x i8], align 4
  %v0 = load <8 x i8>, ptr %data, align 1
  %p1 = getelementptr inbounds i8, ptr %data, i64 8
  %v1 = load <8 x i8>, ptr %p1, align 1
  call void @llvm.aarch64.neon.st2lane.v8i8.p0(<8 x i8> %v0, <8 x i8> %v1, i64 6, ptr %temp)
  %t0 = load i8, ptr %temp, align 4
  %e0 = extractelement <8 x i8> %v0, i64 6
  %c0 = icmp eq i8 %t0, %e0
  %q1 = getelementptr inbounds [2 x i8], ptr %temp, i64 0, i64 1
  %t1 = load i8, ptr %q1, align 1
  %e1 = extractelement <8 x i8> %v1, i64 6
  %c1 = icmp eq i8 %t1, %e1
  %ok = select i1 %c0, i1 %c1, i1 false
  %r = select i1 %ok, i32 0, i32 1
  ret i32 %r
}

declare void @llvm.aarch64.neon.st2lane.v8i8.p0(<8 x i8>, <8 x i8>, i64, ptr)
