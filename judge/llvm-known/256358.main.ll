target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(ptr, i64, i64)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%lld\0A\00"

define void @run(ptr %p, i64 %a, i64 %b) {
  %r = call i64 @f(ptr %p, i64 %a, i64 %b)
  %x = call i32 (ptr, ...) @printf(ptr @line, i64 %r)
  ret void
}

define i32 @main() {
  %m = alloca [3 x i8], align 1
  store [3 x i8] c"\00\01\C8", ptr %m, align 1
  %p1 = getelementptr inbounds i8, ptr %m, i64 1
  %p2 = getelementptr inbounds i8, ptr %m, i64 2
  call void @run(ptr %m, i64 1, i64 2)
  call void @run(ptr %p1, i64 1, i64 2)
  call void @run(ptr %p2, i64 1, i64 2)
  call void @run(ptr %m, i64 -7, i64 9)
  ret i32 0
}
