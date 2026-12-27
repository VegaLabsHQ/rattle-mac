target triple = "arm64-apple-macosx14.4.0"

declare i64 @f1(ptr)
declare i64 @f2(ptr)
declare void @f3(ptr, ptr)
declare i32 @printf(ptr, ...)
@fmt = private constant [21 x i8] c"%lld %lld %llu %llu\0A\00"

define i32 @main() {
  %in = alloca i8
  %m = alloca i128, align 16
  %hp = getelementptr i8, ptr %m, i64 8
  store i8 -1, ptr %in
  %a0 = call i64 @f1(ptr %in)
  %b0 = call i64 @f2(ptr %in)
  call void @f3(ptr %in, ptr %m)
  %lo0 = load i64, ptr %m, align 16
  %hi0 = load i64, ptr %hp
  %p0 = call i32 (ptr, ...) @printf(ptr @fmt, i64 %a0, i64 %b0, i64 %lo0, i64 %hi0)
  store i8 5, ptr %in
  %a1 = call i64 @f1(ptr %in)
  %b1 = call i64 @f2(ptr %in)
  call void @f3(ptr %in, ptr %m)
  %lo1 = load i64, ptr %m, align 16
  %hi1 = load i64, ptr %hp
  %p1 = call i32 (ptr, ...) @printf(ptr @fmt, i64 %a1, i64 %b1, i64 %lo1, i64 %hi1)
  store i8 -128, ptr %in
  %a2 = call i64 @f1(ptr %in)
  %b2 = call i64 @f2(ptr %in)
  call void @f3(ptr %in, ptr %m)
  %lo2 = load i64, ptr %m, align 16
  %hi2 = load i64, ptr %hp
  %p2 = call i32 (ptr, ...) @printf(ptr @fmt, i64 %a2, i64 %b2, i64 %lo2, i64 %hi2)
  store i8 127, ptr %in
  %a3 = call i64 @f1(ptr %in)
  %b3 = call i64 @f2(ptr %in)
  call void @f3(ptr %in, ptr %m)
  %lo3 = load i64, ptr %m, align 16
  %hi3 = load i64, ptr %hp
  %p3 = call i32 (ptr, ...) @printf(ptr @fmt, i64 %a3, i64 %b3, i64 %lo3, i64 %hi3)
  ret i32 0
}
