; AArch64 type legalization of llvm.usub.sat.i128 reads the carry flag with the wrong
; polarity, so it returns 0 when there is no borrow and the wrapped difference when there is.
; https://github.com/llvm/llvm-project/issues/55253
target triple = "arm64-apple-macosx14.4.0"

define i128 @foo(i128 %x, i128 %y) {
entry:
  %0 = tail call i128 @llvm.usub.sat.i128(i128 %x, i128 %y)
  ret i128 %0
}

declare i128 @llvm.usub.sat.i128(i128, i128)
