; With BTI, AArch64ExpandPseudo (BLR_BTI) drops the argument registers of a returns_twice
; call when it builds the bundle, so the copy that sets up x0 is deleted as dead.
; https://github.com/llvm/llvm-project/issues/77915
target triple = "arm64-apple-macosx14.4.0"

declare i32 @twice(i64, i32) returns_twice

define i32 @b(i64 %x) #0 {
entry:
  %r1 = call i32 @twice(i64 %x, i32 1) returns_twice
  %r2 = call i32 @twice(i64 %x, i32 1) returns_twice
  %s = add i32 %r1, %r2
  ret i32 %s
}

attributes #0 = { "branch-target-enforcement" }
