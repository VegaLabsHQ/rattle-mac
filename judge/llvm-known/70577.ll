; The AArch64 backend (frame lowering) emits no prologue for a ghccc function,
; so a non-tail call inside it overwrites x30 and the function never returns (it hangs).
; notail keeps the call from being turned into a tail call, as in the report.
; https://github.com/llvm/llvm-project/issues/70577
target triple = "arm64-apple-macosx14.4.0"

@.str = private unnamed_addr constant [6 x i8] c"test\0A\00", align 1

declare i32 @printf(ptr, ...)

define ghccc void @f1() nounwind {
entry:
  %call = notail call i32 (ptr, ...) @printf(ptr @.str)
  ret void
}
