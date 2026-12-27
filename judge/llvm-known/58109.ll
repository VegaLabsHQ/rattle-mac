; An AArch64 combine removes the 'and #0xff' between an i8 add and the subs made for usub.sat,
; although the result of the subs is used as a value, so high bits leak into the result.
; https://github.com/llvm/llvm-project/issues/58109
target triple = "arm64-apple-macosx14.4.0"

define i64 @i(i8 signext %0) {
  %2 = add i8 %0, 1
  %3 = call i8 @llvm.usub.sat.i8(i8 %2, i8 1)
  %4 = zext i8 %3 to i64
  ret i64 %4
}

declare i8 @llvm.usub.sat.i8(i8, i8)
