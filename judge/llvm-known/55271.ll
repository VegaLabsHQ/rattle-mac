; SelectionDAG expands urem by a constant (and abs) of undef without freeze and
; returns any i32, although the result of these operations is restricted.
; https://github.com/llvm/llvm-project/issues/55271
target triple = "arm64-apple-macosx14.4.0"

declare i32 @llvm.umax.i32(i32, i32)
declare i32 @llvm.abs.i32(i32, i1 immarg)

define i32 @umax_urem(i32 %in) {
  %x = call i32 @llvm.umax.i32(i32 undef, i32 undef)
  %y = urem i32 %x, 3
  ret i32 %y
}

define i32 @abs_undef(i32 %in) {
  %x = call i32 @llvm.abs.i32(i32 undef, i1 false)
  ret i32 %x
}
