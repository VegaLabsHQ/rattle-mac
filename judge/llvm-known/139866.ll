; AArch64 custom lowering turns a funnel shift fshl by a constant 0 into fshr by 64,
; which returns the second operand instead of the first (seen in shl i128 1, 0).
; https://github.com/llvm/llvm-project/issues/139866
target triple = "arm64-apple-macosx14.4.0"

define i64 @fshl0(i64 %a, i64 %b) {
  %r = call i64 @llvm.fshl.i64(i64 %a, i64 %b, i64 0)
  ret i64 %r
}

; The shape of the reduced reproducer: the shift amount is a stored 0 read back through a memcpy.
define void @shl_core(ptr %out, ptr %half, ptr %dst, ptr %src) {
start:
  %s = alloca [80 x i8], align 16
  %p48 = getelementptr i8, ptr %s, i64 48
  %p16 = getelementptr i8, ptr %s, i64 16
  %p24 = getelementptr i8, ptr %s, i64 24
  %p32 = getelementptr i8, ptr %s, i64 32
  %p64 = getelementptr i8, ptr %s, i64 64
  store i64 0, ptr %p64, align 16
  store ptr null, ptr %out, align 16
  call void @llvm.memcpy.p0.p0.i64(ptr %dst, ptr %src, i64 6, i1 false)
  call void @llvm.memcpy.p0.p0.i64(ptr %p16, ptr %p48, i64 24, i1 false)
  %h = load i16, ptr %p24, align 8
  %n = load i64, ptr %p32, align 16
  %z = zext i64 %n to i128
  %v = shl i128 1, %z
  store i16 %h, ptr %half, align 8
  store i128 %v, ptr %out, align 16
  ret void
}

declare i64 @llvm.fshl.i64(i64, i64, i64)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
