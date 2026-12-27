; AArch64 GlobalISel interleaved store combine ignores the start indexes of the
; shuffle and emits st2 of the wrong lanes.
; https://github.com/llvm/llvm-project/issues/253240
target triple = "arm64-apple-macosx14.4.0"

define void @f(ptr %p, <2 x i32> %a, <2 x i32> %b) {
  %s = shufflevector <2 x i32> %a, <2 x i32> %b, <4 x i32> <i32 2, i32 0, i32 3, i32 1>
  store <4 x i32> %s, ptr %p, align 4
  ret void
}
