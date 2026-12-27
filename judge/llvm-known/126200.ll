; With emulated TLS on macOS, AArch64 GlobalISel (-O0) refers to the plain symbol
; of a thread_local variable instead of its __emutls_v one, so linking fails.
; https://github.com/llvm/llvm-project/issues/126200
target triple = "arm64-apple-macosx14.4.0"

@aa = thread_local global i32 7, align 4

define void @set_aa(i32 %v) {
  store i32 %v, ptr @aa, align 4
  ret void
}

define i32 @get_aa() {
  %v = load i32, ptr @aa, align 4
  ret i32 %v
}
