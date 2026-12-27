; AArch64 GlobalISel miscompiles a branch on a select whose condition is
; fcmp false: f(false) must return true.
; https://github.com/llvm/llvm-project/issues/90532
target triple = "arm64-apple-macosx14.4.0"

define i1 @f(i1 %V) {
  %C1 = fcmp false double 0.000000e+00, 0.000000e+00
  %brmerge = select i1 %C1, i1 true, i1 %V
  br i1 %brmerge, label %common.ret, label %SW_C

common.ret:
  %common.ret.op = phi i1 [ %C, %SW_C ], [ false, %0 ]
  ret i1 %common.ret.op

SW_C:
  %Y = icmp ult i1 false, false
  %C = icmp ule i1 %Y, false
  br label %common.ret
}
