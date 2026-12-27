target triple = "arm64-apple-macosx14.4.0"

declare i32 @b(i64)
declare i32 @printf(ptr, ...)
@a = private constant [9 x i8] c"%lld %d\0A\00"
@d = private constant [4 x i8] c"%d\0A\00"

define i32 @twice(i64 %x, i32 %v) returns_twice {
  call i32 (ptr, ...) @printf(ptr @a, i64 %x, i32 %v)
  ret i32 99
}

define i32 @main() {
  %r = call i32 @b(i64 1234567890123)
  call i32 (ptr, ...) @printf(ptr @d, i32 %r)
  %q = call i32 @b(i64 -7)
  call i32 (ptr, ...) @printf(ptr @d, i32 %q)
  ret i32 0
}
