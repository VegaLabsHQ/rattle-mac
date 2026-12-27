target triple = "arm64-apple-macosx14.4.0"

@c1 = constant [8 x i8] c"\01\01\01\01\01\01\01\01"
@c0 = constant [8 x i8] zeroinitializer

declare i32 @f(ptr, ptr, i64)
declare i32 @printf(ptr, ...)
@d = private constant [7 x i8] c"%d %d\0A\00"

define void @p(ptr %c) {
  %x = alloca i32, align 4
  store i32 0, ptr %x, align 4
  %r = call i32 @f(ptr %c, ptr %x, i64 8)
  %v = load i32, ptr %x, align 4
  call i32 (ptr, ...) @printf(ptr @d, i32 %r, i32 %v)
  ret void
}

define i32 @main() {
  call void @p(ptr @c1)
  call void @p(ptr @c0)
  ret i32 0
}
