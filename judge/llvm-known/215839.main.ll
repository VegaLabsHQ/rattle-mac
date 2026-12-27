target triple = "arm64-apple-macosx14.4.0"

declare i32 @case_eq(ptr, ptr)
declare i32 @case_ult(ptr, ptr)
declare i32 @case_switch(ptr, ptr, ptr)
declare i32 @printf(ptr, ...)
@two = private constant [7 x i8] c"%d %d\0A\00"
@three = private constant [10 x i8] c"%d %d %u\0A\00"

define internal void @run(i16 %x) {
  %p = alloca i16, align 2
  %sx = alloca i32, align 4
  %sum = alloca i16, align 2
  store i16 %x, ptr %p, align 2
  %r1 = call i32 @case_eq(ptr %p, ptr %sx)
  %s1 = load i32, ptr %sx, align 4
  call i32 (ptr, ...) @printf(ptr @two, i32 %r1, i32 %s1)
  %r2 = call i32 @case_ult(ptr %p, ptr %sx)
  %s2 = load i32, ptr %sx, align 4
  call i32 (ptr, ...) @printf(ptr @two, i32 %r2, i32 %s2)
  %r3 = call i32 @case_switch(ptr %p, ptr %sx, ptr %sum)
  %s3 = load i32, ptr %sx, align 4
  %a = load i16, ptr %sum, align 2
  %az = zext i16 %a to i32
  call i32 (ptr, ...) @printf(ptr @three, i32 %r3, i32 %s3, i32 %az)
  ret void
}

define i32 @main() {
  call void @run(i16 -27040)
  call void @run(i16 -10853)
  call void @run(i16 10)
  call void @run(i16 28618)
  ret i32 0
}
