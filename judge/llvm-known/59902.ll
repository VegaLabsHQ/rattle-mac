; The AArch64 backend miscompiles llvm.smax.i64 of a constant select:
; it compares a value with itself using gt and returns 0 instead of 1.
; https://github.com/llvm/llvm-project/issues/59902
target triple = "arm64-apple-macosx14.4.0"

define i1 @f() {
  %1 = select i1 false, i64 0, i64 9006649496829950
  %2 = call i64 @llvm.smax.i64(i64 %1, i64 9006649496829950)
  %3 = icmp eq i64 %2, 9006649496829950
  ret i1 %3
}

declare i64 @llvm.smax.i64(i64, i64)
