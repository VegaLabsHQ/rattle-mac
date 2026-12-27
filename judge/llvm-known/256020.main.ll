target triple = "arm64-apple-macosx14.4.0"

declare void @read(ptr, ptr)
declare i32 @printf(ptr, ...)
@line = private constant [13 x i8] c"%d %d %d %d\0A\00"

; %r = { calls made, call that fails }
define void @next(ptr %slot, ptr %r) {
  %n = load i32, ptr %r
  %failp = getelementptr i32, ptr %r, i64 1
  %fail = load i32, ptr %failp
  %bad = icmp eq i32 %n, %fail
  %st = zext i1 %bad to i8
  store i8 %st, ptr %slot
  %val = getelementptr i8, ptr %slot, i64 4
  %v = add i32 %n, 10
  store i32 %v, ptr %val
  %n1 = add i32 %n, 1
  store i32 %n1, ptr %r
  ret void
}

define i32 @main() {
  %out = alloca [4 x i32]
  %r = alloca [2 x i32]
  %failp = getelementptr i32, ptr %r, i64 1
  %p1 = getelementptr i32, ptr %out, i64 1
  %p2 = getelementptr i32, ptr %out, i64 2
  %p3 = getelementptr i32, ptr %out, i64 3
  store <4 x i32> <i32 -1, i32 -2, i32 -3, i32 -4>, ptr %out, align 4
  store i32 0, ptr %r
  store i32 100, ptr %failp
  call void @read(ptr %out, ptr %r)
  %a0 = load i32, ptr %out
  %b0 = load i32, ptr %p1
  %c0 = load i32, ptr %p2
  %d0 = load i32, ptr %p3
  %q0 = call i32 (ptr, ...) @printf(ptr @line, i32 %a0, i32 %b0, i32 %c0, i32 %d0)
  store <4 x i32> <i32 -1, i32 -2, i32 -3, i32 -4>, ptr %out, align 4
  store i32 0, ptr %r
  store i32 2, ptr %failp
  call void @read(ptr %out, ptr %r)
  %a1 = load i32, ptr %out
  %b1 = load i32, ptr %p1
  %c1 = load i32, ptr %p2
  %d1 = load i32, ptr %p3
  %q1 = call i32 (ptr, ...) @printf(ptr @line, i32 %a1, i32 %b1, i32 %c1, i32 %d1)
  ret i32 0
}
