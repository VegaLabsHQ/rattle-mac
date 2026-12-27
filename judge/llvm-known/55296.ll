; Type promotion of a funnel shift (PromoteIntRes_FunnelShift) takes the i7 shift amount
; with unknown high bits, so the urem by 7 uses a wrong amount. f(8, 0, 39) must be 0.
; https://github.com/llvm/llvm-project/issues/55296
target triple = "arm64-apple-macosx14.4.0"

declare i7 @llvm.fshl.i7(i7, i7, i7)

define i7 @f(i7 %0, i7 %1, i6 %2) {
  %4 = sext i6 %2 to i7
  %5 = call i7 @llvm.fshl.i7(i7 %0, i7 %1, i7 %4)
  ret i7 %5
}
