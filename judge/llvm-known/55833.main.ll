target triple = "arm64-apple-macosx14.4.0"

declare i64 @f(i64)
declare i32 @printf(ptr, ...)
@d = private constant [6 x i8] c"%llx\0A\00"

define i32 @main() {
  %r0 = call i64 @f(i64 140737488355328)
  call i32 (ptr, ...) @printf(ptr @d, i64 %r0)
  %r1 = call i64 @f(i64 20014547599360)
  call i32 (ptr, ...) @printf(ptr @d, i64 %r1)
  %r2 = call i64 @f(i64 -4294967296)
  call i32 (ptr, ...) @printf(ptr @d, i64 %r2)
  %r3 = call i64 @f(i64 1311768467463790320)
  call i32 (ptr, ...) @printf(ptr @d, i64 %r3)
  ret i32 0
}
