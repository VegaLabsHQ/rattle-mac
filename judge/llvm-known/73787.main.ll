target triple = "arm64-apple-macosx14.4.0"

@out = global i32 0

declare void @a(i32)
declare i32 @printf(ptr, ...)
@d = private constant [4 x i8] c"%d\0A\00"

define i32 @twice() returns_twice {
  ret i32 0
}

define void @p(i32 %b) {
  call void @a(i32 %b)
  %v = load volatile i32, ptr @out, align 4
  call i32 (ptr, ...) @printf(ptr @d, i32 %v)
  ret void
}

define i32 @main() {
  call void @p(i32 5)
  call void @p(i32 0)
  call void @p(i32 -1)
  ret i32 0
}
