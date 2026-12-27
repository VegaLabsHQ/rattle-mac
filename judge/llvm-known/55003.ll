; GlobalISel lowers fshl with an undef shift amount so that the result is none of the
; values any shift amount could give (4 for x = 0, y = 4).
; https://github.com/llvm/llvm-project/issues/55003
target triple = "arm64-apple-macosx14.4.0"

declare i32 @llvm.fshl.i32(i32, i32, i32)

define i32 @fshl_undef_shift_amount(i32 %x, i32 %y) {
  %r = call i32 @llvm.fshl.i32(i32 %x, i32 %y, i32 undef)
  ret i32 %r
}
