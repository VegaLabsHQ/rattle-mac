target triple = "arm64-apple-macosx14.4.0"

declare i8 @f(ptr, i64)
declare i32 @printf(ptr, ...)
@d = private constant [4 x i8] c"%d\0A\00"

define void @ext() {
  ret void
}

define void @p(i8 %byte, i64 %n) {
  %m = alloca i8, align 1
  store i8 %byte, ptr %m, align 1
  %r = call i8 @f(ptr %m, i64 %n)
  %z = zext i8 %r to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z)
  ret void
}

define i32 @main() {
  call void @p(i8 -76, i64 -1)
  call void @p(i8 1, i64 5)
  call void @p(i8 1, i64 -1)
  call void @p(i8 0, i64 0)
  ret i32 0
}
