target triple = "arm64-apple-macosx14.4.0"

declare void @f(ptr)
declare i32 @printf(ptr, ...)
@line = private constant [7 x i8] c"%d %d\0A\00"
@a = global [2 x i32] [i32 255, i32 1000]
@b = global [2 x i32] [i32 -1, i32 5]

define internal void @run(ptr %p) {
  call void @f(ptr %p)
  %x = load i32, ptr %p
  %q = getelementptr i32, ptr %p, i64 1
  %y = load i32, ptr %q
  %r = call i32 (ptr, ...) @printf(ptr @line, i32 %x, i32 %y)
  ret void
}

define i32 @main() {
  call void @run(ptr @a)
  call void @run(ptr @b)
  ret i32 0
}
