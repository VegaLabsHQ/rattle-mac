target triple = "arm64-apple-macosx14.4.0"

declare void @f(ptr, <2 x i32>, <2 x i32>)
declare i32 @printf(ptr, ...)
@fmt = private constant [13 x i8] c"%d %d %d %d\0A\00"

define i32 @main() {
  %p = alloca [4 x i32], align 4
  call void @f(ptr %p, <2 x i32> <i32 10, i32 11>, <2 x i32> <i32 20, i32 21>)
  %a = load i32, ptr %p, align 4
  %p1 = getelementptr i32, ptr %p, i64 1
  %b = load i32, ptr %p1, align 4
  %p2 = getelementptr i32, ptr %p, i64 2
  %c = load i32, ptr %p2, align 4
  %p3 = getelementptr i32, ptr %p, i64 3
  %d = load i32, ptr %p3, align 4
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %a, i32 %b, i32 %c, i32 %d)
  ret i32 0
}
