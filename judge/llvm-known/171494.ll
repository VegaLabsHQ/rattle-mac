; AArch64 GlobalISel: an atomic store of a half bitcast to i16 reads NZCV (mrs)
; instead of moving the floating-point register, so garbage is stored.
; https://github.com/llvm/llvm-project/issues/171494
target triple = "arm64-apple-macosx14.4.0"

define void @atomic_store_half(ptr %addr, half %val) {
  %ival = bitcast half %val to i16
  store atomic i16 %ival, ptr %addr release, align 2
  ret void
}
