; The AArch64 MachineCombiner gather-lane pattern (getGatherLanePattern) moves volatile lane
; loads behind other volatile loads, which changes the order of volatile accesses.
; https://github.com/llvm/llvm-project/issues/256015
target triple = "arm64-apple-macosx14.4.0"

define <4 x i32> @f(ptr %p) {
  %a0 = load volatile i32, ptr %p, align 4
  %b0 = load volatile i32, ptr %p, align 4
  %p1 = getelementptr inbounds i8, ptr %p, i64 4
  %a1 = load volatile i32, ptr %p1, align 4
  %b1 = load volatile i32, ptr %p1, align 4
  %p2 = getelementptr inbounds i8, ptr %p, i64 8
  %a2 = load volatile i32, ptr %p2, align 4
  %b2 = load volatile i32, ptr %p2, align 4
  %p3 = getelementptr inbounds i8, ptr %p, i64 12
  %a3 = load volatile i32, ptr %p3, align 4
  %b3 = load volatile i32, ptr %p3, align 4
  %v0 = insertelement <4 x i32> poison, i32 %a0, i64 0
  %v1 = insertelement <4 x i32> %v0, i32 %a1, i64 1
  %v2 = insertelement <4 x i32> %v1, i32 %a2, i64 2
  %v3 = insertelement <4 x i32> %v2, i32 %a3, i64 3
  ret <4 x i32> %v3
}
