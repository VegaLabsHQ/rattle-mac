target triple = "arm64-apple-macosx14.4.0"

@pool = hidden global [16 x i64] zeroinitializer
declare void @after_load(ptr, ptr, ptr)
declare void @call_f(ptr, ptr, ptr, ptr)
declare i32 @printf(ptr, ...)
@f2 = private constant [9 x i8] c"%d %llu\0A\00"
@f4 = private constant [15 x i8] c"%llu %d %d %d\0A\00"

define void @observe(ptr %p) {
  %q = getelementptr i8, ptr %p, i64 16
  %v = load ptr, ptr %q, align 8
  %c = icmp eq ptr %v, @pool
  %z = zext i1 %c to i32
  %q2 = getelementptr i8, ptr %p, i64 24
  %t = load ptr, ptr %q2, align 8
  %ti = load i64, ptr %t, align 8
  call i32 (ptr, ...) @printf(ptr @f2, i32 %z, i64 %ti)
  ret void
}

define i32 @main() {
  %src = alloca i64, align 8
  %dst = alloca i64, align 8
  %out = alloca ptr, align 8
  store i64 1234, ptr %src, align 8
  call void @after_load(ptr %src, ptr %dst, ptr %out)
  %d = load i64, ptr %dst, align 8
  %o = load ptr, ptr %out, align 8
  %c = icmp eq ptr %o, @pool
  %z = zext i1 %c to i32
  call i32 (ptr, ...) @printf(ptr @f2, i32 %z, i64 %d)

  %a = alloca i64, align 8
  %typ = alloca i64, align 8
  %pair = alloca [2 x i64], align 8
  %val = alloca i64, align 8
  store i64 99, ptr %a, align 8
  store i64 77, ptr %typ, align 8
  store i64 55, ptr %val, align 8
  call void @call_f(ptr %a, ptr %typ, ptr %pair, ptr %val)
  %a0 = load i64, ptr %a, align 8
  %p0 = load i64, ptr %pair, align 8
  %z0 = icmp eq i64 %p0, 0
  %z0i = zext i1 %z0 to i32
  %p1a = getelementptr i8, ptr %pair, i64 8
  %p1 = load ptr, ptr %p1a, align 8
  %e1 = icmp eq ptr %p1, %val
  %e1i = zext i1 %e1 to i32
  call i32 (ptr, ...) @printf(ptr @f4, i64 %a0, i32 %z0i, i32 %e1i, i32 1)
  ret i32 0
}
