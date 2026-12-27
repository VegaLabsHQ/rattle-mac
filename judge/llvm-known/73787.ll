; With BTI, AArch64ExpandPseudo (BLR_BTI) drops the register mask of a returns_twice call,
; so machine copy propagation reads the argument from w0, which the call has clobbered.
; https://github.com/llvm/llvm-project/issues/73787
target triple = "arm64-apple-macosx14.4.0"

@out = external global i32

declare i32 @twice() returns_twice

define void @a(i32 %b) #0 {
entry:
  %r = call i32 @twice() returns_twice
  %c = icmp eq i32 %b, 0
  br i1 %c, label %zero, label %nonzero

nonzero:
  store volatile i32 1, ptr @out, align 4
  ret void

zero:
  store volatile i32 2, ptr @out, align 4
  ret void
}

attributes #0 = { "branch-target-enforcement" }
