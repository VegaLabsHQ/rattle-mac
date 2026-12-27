; AArch64 instruction selection patterns turn the sign extension of an i8 value shifted right
; by 8 or more into sbfiz, so the result is the value shifted left instead of its sign.
; https://github.com/llvm/llvm-project/issues/241864
target triple = "arm64-apple-macosx14.4.0"

define i64 @f1(ptr %p) {
  %x = load i8, ptr %p, align 1
  %s = ashr i8 %x, 7
  %r = sext i8 %s to i64
  ret i64 %r
}

define i64 @f2(ptr %p) {
  %x = load i8, ptr %p, align 1
  %e = sext i8 %x to i32
  %s = ashr i32 %e, 31
  %r = sext i32 %s to i64
  ret i64 %r
}

define void @f3(ptr %p, ptr %m) {
  %x = load i8, ptr %p, align 1
  %s = ashr i8 %x, 7
  %w = sext i8 %s to i65
  %z = zext i65 %w to i128
  store i128 %z, ptr %m, align 16
  ret void
}
