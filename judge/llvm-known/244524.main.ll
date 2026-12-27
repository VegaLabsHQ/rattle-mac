target triple = "arm64-apple-macosx14.4.0"

declare void @f(ptr, ptr)
declare i32 @printf(ptr, ...)
@d = private constant [11 x i8] c"%llx %llx\0A\00"

define internal void @run(i64 %a, i64 %b) {
  %pa = alloca <2 x i64>, align 16
  %po = alloca <2 x i64>, align 16
  %v0 = insertelement <2 x i64> zeroinitializer, i64 %a, i32 0
  %v1 = insertelement <2 x i64> %v0, i64 %b, i32 1
  store <2 x i64> %v1, ptr %pa, align 16
  store <2 x i64> zeroinitializer, ptr %po, align 16
  call void @f(ptr %pa, ptr %po)
  %r = load <2 x i64>, ptr %po, align 16
  %x = extractelement <2 x i64> %r, i32 0
  %y = extractelement <2 x i64> %r, i32 1
  call i32 (ptr, ...) @printf(ptr @d, i64 %x, i64 %y)
  ret void
}

define i32 @main() {
  call void @run(i64 1, i64 3)
  call void @run(i64 2, i64 5)
  ret i32 0
}
