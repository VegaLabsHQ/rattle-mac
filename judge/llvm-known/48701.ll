; AArch64 FastISel emits no instruction for sext i32 -> i64 of a signext argument,
; so after a spill and reload around a call the upper 32 bits are not the sign bits.
; https://github.com/llvm/llvm-project/issues/48701
target triple = "arm64-apple-macosx14.4.0"

declare void @ext()

define i64 @f(i32 signext %a) "frame-pointer"="non-leaf" {
  call void @ext()
  %s = sext i32 %a to i64
  ret i64 %s
}

define i32 @g(i32 signext %a) "frame-pointer"="non-leaf" {
  call void @ext()
  %s = sext i32 %a to i64
  %c = icmp slt i64 %s, 0
  %r = zext i1 %c to i32
  ret i32 %r
}
