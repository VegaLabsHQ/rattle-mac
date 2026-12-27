; The AArch64 SelectionDAG backend folds a non-canonical i8 add + unsigned icmp
; of constants to false (159 is below 243, so the result is true).
; https://github.com/llvm/llvm-project/issues/55627
target triple = "arm64-apple-macosx14.4.0"

define i1 @f() {
  %1 = add i8 0, 159
  %2 = icmp ugt i8 243, %1
  ret i1 %2
}
