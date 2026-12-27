target triple = "arm64-apple-macosx14.4.0"

declare void @atomic_store_half(ptr, half)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%u\0A\00"

define i32 @main() {
  %p = alloca i16, align 2
  store i16 0, ptr %p, align 2
  call void @atomic_store_half(ptr %p, half 0xH3E00)
  %v1 = load i16, ptr %p, align 2
  %v2 = zext i16 %v1 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %v2)
  store i16 0, ptr %p, align 2
  call void @atomic_store_half(ptr %p, half 0xHC000)
  %v3 = load i16, ptr %p, align 2
  %v4 = zext i16 %v3 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %v4)
  store i16 0, ptr %p, align 2
  call void @atomic_store_half(ptr %p, half 0xH7BFF)
  %v5 = load i16, ptr %p, align 2
  %v6 = zext i16 %v5 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %v6)
  ret i32 0
}
