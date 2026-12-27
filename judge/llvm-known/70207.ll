; AArch64 GlobalISel call lowering: the tail call eligibility check changes the
; argument flags, so the i128 arguments of a call marked tail are passed wrongly.
; https://github.com/llvm/llvm-project/issues/70207
target triple = "arm64-apple-macosx14.4.0"

declare void @func(i64, i64, i64, i64, i64, i128, i128)

define void @test(i128 %arg1, i128 %arg2) nounwind {
  tail call void @func(i64 0, i64 0, i64 0, i64 0, i64 0, i128 %arg1, i128 %arg2)
  ret void
}
