; The AArch64 backend (SelectionDAG) drops a multiplication by 0x80000000 that is an
; opaque constant (from the bitcast) and returns x unchanged.
; https://github.com/llvm/llvm-project/issues/97147
target triple = "arm64-apple-macosx14.4.0"

define i32 @shift_overflow(i32 %x) {
  %const = bitcast i32 2147483648 to i32
  %r = mul i32 %x, %const
  ret i32 %r
}
