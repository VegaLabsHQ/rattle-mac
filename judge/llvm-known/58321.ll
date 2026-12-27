; The AArch64 backend (SelectionDAG to MachineIR) loses a freeze of poison: the two
; uses of the frozen value may read different registers, so f can return a value
; that is not y * (y >>s 3) for any y.
; https://github.com/llvm/llvm-project/issues/58321
target triple = "arm64-apple-macosx14.4.0"

define i32 @f(i32 %0) {
  %2 = ashr i32 %0, 32
  %3 = freeze i32 %2
  %4 = ashr i32 %3, 3
  %5 = mul i32 %3, %4
  ret i32 %5
}
