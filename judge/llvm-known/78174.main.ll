target triple = "arm64-apple-macosx14.4.0"

declare i32 @f(ptr)
declare i32 @printf(ptr, ...)
@d = private constant [7 x i8] c"%d %d\0A\00"

define i32 @main() {
  %slot = alloca ptr, align 8
  %keep = alloca i32, align 4
  store volatile i32 1234, ptr %keep, align 4
  %a = call i32 @f(ptr %slot)
  %k = load volatile i32, ptr %keep, align 4
  call i32 (ptr, ...) @printf(ptr @d, i32 %a, i32 %k)
  %b = call i32 @f(ptr %slot)
  %k2 = load volatile i32, ptr %keep, align 4
  call i32 (ptr, ...) @printf(ptr @d, i32 %b, i32 %k2)
  ret i32 0
}
