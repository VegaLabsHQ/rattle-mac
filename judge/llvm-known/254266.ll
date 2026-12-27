; AArch64 GlobalISel forms a bitfield extract of width 0 (G_UBFX) in its combiners and selects
; it as UBFM with imms < immr, which is a left shift. All of f and g return 0; h returns a == 0.
; https://github.com/llvm/llvm-project/issues/254266
target triple = "arm64-apple-macosx14.4.0"

define i32 @f(i32 %a, i32 %b) {
  %x0 = trunc i32 %a to i4
  %x1 = trunc i32 %b to i4
  %x2 = udiv i4 %x0, 11
  %x3 = shl i4 %x1, 3
  %x4 = and i4 %x3, %x2
  %r = zext i4 %x4 to i32
  ret i32 %r
}

define i32 @g(i32 %a, i32 %b) {
  %x0 = trunc i32 %a to i8
  %x1 = trunc i32 %b to i8
  %x2 = udiv i8 %x0, 11
  %x3 = shl i8 %x1, 7
  %x4 = and i8 %x3, %x2
  %r = zext i8 %x4 to i32
  ret i32 %r
}

define i32 @h(i32 %a, i32 %b) {
  %x = lshr i32 %a, 1
  %y = and i32 %x, 0
  %c = icmp ule i32 %a, %y
  %r = zext i1 %c to i32
  ret i32 %r
}
