; AArch64 GlobalISel: a caller zero-extends an i1 signext argument, while the callee
; (and SelectionDAG) assumes that it was sign-extended to 32 bits.
; https://github.com/llvm/llvm-project/issues/57181
target triple = "arm64-apple-macosx14.4.0"

define i32 @assertsext_sub_1(i1 signext %0, i32 %1) {
  %3 = zext i1 %0 to i32
  %4 = sub i32 %1, %3
  ret i32 %4
}

define i32 @f(i1 signext %0) {
  %r = sext i1 %0 to i32
  ret i32 %r
}

define i32 @g() {
  %r = call i32 @f(i1 signext true)
  ret i32 %r
}

define i32 @h(i1 %x) {
  %r = call i32 @f(i1 signext %x)
  ret i32 %r
}
