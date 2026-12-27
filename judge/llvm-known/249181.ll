; AArch64CollectLOH emits an AdrpAdd linker hint although the destination of the
; ADD is redefined between the ADRP and the ADD; the linker then loses the address.
; https://github.com/llvm/llvm-project/issues/249181
target triple = "arm64-apple-macosx14.4.0"

@pool = external hidden global [16 x i64]

declare void @observe(ptr)

define void @after_load(ptr %src, ptr %dst, ptr %out) {
  %v = load i64, ptr %src, align 8
  store i64 %v, ptr %dst, align 8
  store ptr @pool, ptr %out, align 8
  ret void
}

define fastcc { ptr, i64, i64 } @f(ptr %0, ptr %typ, i1 %1, i1 %2, ptr %3, ptr %4, ptr %5, ptr %6, ptr %7) {
  %9 = alloca { i64, ptr, ptr, { ptr, ptr } }, align 8
  br i1 %1, label %10, label %common.ret

10:
  br i1 %2, label %12, label %common.ret

common.ret:
  ret { ptr, i64, i64 } zeroinitializer

12:
  store i64 0, ptr %0, align 8
  store i8 0, ptr %0, align 1
  store i64 0, ptr %6, align 8
  %13 = getelementptr i8, ptr %6, i64 8
  store ptr %7, ptr %13, align 8
  %14 = getelementptr i8, ptr %9, i64 16
  store ptr @pool, ptr %14, align 8
  %15 = getelementptr i8, ptr %9, i64 24
  store ptr %typ, ptr %15, align 8
  call void @observe(ptr %9)
  br label %common.ret
}

define void @call_f(ptr %a, ptr %typ, ptr %out, ptr %v) {
  %r = call fastcc { ptr, i64, i64 } @f(ptr %a, ptr %typ, i1 true, i1 true, ptr null, ptr null, ptr null, ptr %out, ptr %v)
  ret void
}
