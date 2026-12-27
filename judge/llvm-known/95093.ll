; AArch64 call lowering uses the preserve_none register assignment for variadic
; arguments too, while va_start and va_arg expect the C convention locations.
; https://github.com/llvm/llvm-project/issues/95093
target triple = "arm64-apple-macosx14.4.0"

define preserve_nonecc i32 @F1(i32 %p5, ...) {
  %vl = alloca ptr, align 8
  call void @llvm.va_start.p0(ptr %vl)
  %v = va_arg ptr %vl, i32
  call void @llvm.va_end.p0(ptr %vl)
  ret i32 %v
}

declare void @llvm.va_start.p0(ptr)
declare void @llvm.va_end.p0(ptr)
