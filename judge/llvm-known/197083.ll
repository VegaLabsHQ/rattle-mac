; The AArch64 backend selects the 16-bit register form of scvtf/ucvtf/fcvtzs/fcvtzu for the
; fixed-point conversion intrinsics between half and i32 or i64, dropping the upper integer bits.
; https://github.com/llvm/llvm-project/issues/197083
target triple = "arm64-apple-macosx14.4.0"

define half @s32_to_f16(i32 %a) {
  %r = call half @llvm.aarch64.neon.vcvtfxs2fp.f16.i32(i32 %a, i32 16)
  ret half %r
}

define half @u32_to_f16(i32 %a) {
  %r = call half @llvm.aarch64.neon.vcvtfxu2fp.f16.i32(i32 %a, i32 16)
  ret half %r
}

define half @s64_to_f16(i64 %a) {
  %r = call half @llvm.aarch64.neon.vcvtfxs2fp.f16.i64(i64 %a, i32 16)
  ret half %r
}

define half @u64_to_f16(i64 %a) {
  %r = call half @llvm.aarch64.neon.vcvtfxu2fp.f16.i64(i64 %a, i32 16)
  ret half %r
}

define i32 @f16_to_s32(half %a) {
  %r = call i32 @llvm.aarch64.neon.vcvtfp2fxs.i32.f16(half %a, i32 16)
  ret i32 %r
}

define i32 @f16_to_u32(half %a) {
  %r = call i32 @llvm.aarch64.neon.vcvtfp2fxu.i32.f16(half %a, i32 16)
  ret i32 %r
}

define i64 @f16_to_s64(half %a) {
  %r = call i64 @llvm.aarch64.neon.vcvtfp2fxs.i64.f16(half %a, i32 16)
  ret i64 %r
}

define i64 @f16_to_u64(half %a) {
  %r = call i64 @llvm.aarch64.neon.vcvtfp2fxu.i64.f16(half %a, i32 16)
  ret i64 %r
}

declare half @llvm.aarch64.neon.vcvtfxs2fp.f16.i32(i32, i32)
declare half @llvm.aarch64.neon.vcvtfxu2fp.f16.i32(i32, i32)
declare half @llvm.aarch64.neon.vcvtfxs2fp.f16.i64(i64, i32)
declare half @llvm.aarch64.neon.vcvtfxu2fp.f16.i64(i64, i32)
declare i32 @llvm.aarch64.neon.vcvtfp2fxs.i32.f16(half, i32)
declare i32 @llvm.aarch64.neon.vcvtfp2fxu.i32.f16(half, i32)
declare i64 @llvm.aarch64.neon.vcvtfp2fxs.i64.f16(half, i32)
declare i64 @llvm.aarch64.neon.vcvtfp2fxu.i64.f16(half, i32)
