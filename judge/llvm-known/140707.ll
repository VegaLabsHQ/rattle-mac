; AArch64 lowers ctpop through addv and then inserts the any-extended result into a
; vector lane with a byte move, so the other three bytes of the 32-bit lane are not written.
; https://github.com/llvm/llvm-project/issues/140707
target triple = "arm64-apple-macosx14.4.0"

define void @f(ptr %p) {
  %1 = load <2 x i32>, ptr %p, align 4
  %2 = extractelement <2 x i32> %1, i64 0
  %3 = call i32 @llvm.ctpop.i32(i32 %2)
  %4 = insertelement <2 x i32> <i32 -1, i32 poison>, i32 %3, i64 1
  %5 = sub <2 x i32> %1, %4
  store <2 x i32> %5, ptr %p, align 4
  ret void
}

declare i32 @llvm.ctpop.i32(i32)
