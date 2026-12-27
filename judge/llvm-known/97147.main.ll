target triple = "arm64-apple-macosx14.4.0"

declare i32 @shift_overflow(i32)
declare i32 @printf(ptr, ...)
@u = private constant [4 x i8] c"%u\0A\00"

define void @p(i32 %x) {
  %r = call i32 @shift_overflow(i32 %x)
  call i32 (ptr, ...) @printf(ptr @u, i32 %r)
  ret void
}

define i32 @main() {
  call void @p(i32 3)
  call void @p(i32 2)
  call void @p(i32 -1)
  ret i32 0
}
