target triple = "arm64-apple-macosx14.4.0"

declare ghccc void @f1()
declare i32 @printf(ptr, ...)
@d = private constant [10 x i8] c"after %d\0A\00"

define i32 @main() {
  call ghccc void @f1()
  call i32 (ptr, ...) @printf(ptr @d, i32 1)
  call ghccc void @f1()
  call i32 (ptr, ...) @printf(ptr @d, i32 2)
  ret i32 0
}
