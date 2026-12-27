; Without +bf16, the vector fadd of bfloat is rounded back from float with a ties-to-even bias
; taken from a loaded operand instead of the sum, so exact ties round the wrong way.
; https://github.com/llvm/llvm-project/issues/240103
target triple = "arm64-apple-macosx14.4.0"

define void @vadd(ptr %c, ptr %a, ptr %b) {
  %x = load <8 x bfloat>, ptr %a
  %y = load <8 x bfloat>, ptr %b
  %z = fadd <8 x bfloat> %x, %y
  store <8 x bfloat> %z, ptr %c
  ret void
}
