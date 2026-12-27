; DAGCombiner::foldSelectCCToShiftAnd turns a select into an and without freezing an
; operand that may be poison (load with !range), so the result for negative n is not 0.
; https://github.com/llvm/llvm-project/issues/254656
target triple = "arm64-apple-macosx14.4.0"

declare void @ext()

define i8 @f(ptr %a, i64 %n) {
entry:
  %val = load i8, ptr %a, align 1, !range !0
  %cmp = icmp sgt i64 %n, -1
  br i1 %cmp, label %then, label %exit

then:
  call void @ext()
  br label %exit

exit:
  %r = select i1 %cmp, i8 %val, i8 0
  ret i8 %r
}

!0 = !{i8 0, i8 2}
