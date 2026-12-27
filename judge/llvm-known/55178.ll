; AArch64 SelectionDAG: icmp of undef with a shifted i8 is lowered to a compare of
; a register with its own sign extension, so it yields true although nothing is
; signed-less-than -128 (%X == 7).
; https://github.com/llvm/llvm-project/issues/55178
target triple = "arm64-apple-macosx14.4.0"

define i1 @test14(i8 %X) {
  %1 = shl i8 -113, %X
  %cmp = icmp slt i8 undef, %1
  ret i1 %cmp
}
