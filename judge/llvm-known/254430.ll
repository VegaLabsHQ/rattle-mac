; At -O0 AArch64 GlobalISel folds icmp of (sub nsw 0, x) into CMN and swaps the
; predicate twice when the compare feeds a branch and a value: the value is wrong.
; https://github.com/llvm/llvm-project/issues/254430
target triple = "arm64-apple-macosx14.4.0"

define i1 @f(i64 %x) {
  %neg = sub nsw i64 0, %x
  %c = icmp sle i64 %neg, 3
  br i1 %c, label %a, label %b

a:
  ret i1 %c

b:
  ret i1 %c
}
