; SelectOptimize (CodeGen) sinks the single-use entry-block alloca of a select operand into
; the loop, so each iteration reads a new uninitialized object. The pass leaves the select alone
; for apple-m1, so target-cpu names another core that has no features beyond it.
; https://github.com/llvm/llvm-project/issues/248694
target triple = "arm64-apple-macosx14.4.0"

define i32 @f(ptr %c, ptr %p, i64 %n) #0 {
entry:
  %a = alloca i32, align 4
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %i.next, %latch ]
  %acc = phi i32 [ 0, %entry ], [ %acc.next, %latch ]
  %cp = getelementptr i8, ptr %c, i64 %i
  %cv = load i8, ptr %cp, align 1
  %cb = icmp ne i8 %cv, 0
  %r = select i1 %cb, ptr %a, ptr %p, !prof !0
  %first = icmp eq i64 %i, 0
  br i1 %first, label %latch, label %read

read:
  %v = load i32, ptr %r, align 4
  br label %latch

latch:
  %vv = phi i32 [ 0, %loop ], [ %v, %read ]
  %acc.next = add i32 %acc, %vv
  store i32 7, ptr %r, align 4
  %i.next = add i64 %i, 1
  %cmp = icmp ult i64 %i.next, %n
  br i1 %cmp, label %loop, label %exit

exit:
  ret i32 %acc.next
}

attributes #0 = { "target-cpu"="cortex-a72" }

!0 = !{!"branch_weights", i32 1000, i32 1}
