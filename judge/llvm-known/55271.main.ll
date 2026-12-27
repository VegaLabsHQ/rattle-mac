target triple = "arm64-apple-macosx14.4.0"

declare i32 @umax_urem(i32)
declare i32 @abs_undef(i32)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"

define void @check(i32 %in) {
  %a = call i32 @umax_urem(i32 %in)
  %ac = icmp ult i32 %a, 3
  %az = zext i1 %ac to i32
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i32 %az)
  %b = call i32 @abs_undef(i32 %in)
  %bc = icmp ule i32 %b, -2147483648
  %bz = zext i1 %bc to i32
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i32 %bz)
  ret void
}

define i32 @main() {
  call void @check(i32 -1)
  call void @check(i32 -123456789)
  ret i32 0
}
