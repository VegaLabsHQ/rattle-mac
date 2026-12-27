target triple = "arm64-apple-macosx14.4.0"

declare i32 @fshl_scalar_undef_shamt()
declare i32 @llvm.ctpop.i32(i32)
declare i32 @printf(ptr, ...)
@d = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %r = call i32 @fshl_scalar_undef_shamt()
  %v = freeze i32 %r
  %n = call i32 @llvm.ctpop.i32(i32 %v)
  %one = icmp eq i32 %n, 1
  %top = icmp eq i32 %v, -2147483647
  %ok = or i1 %one, %top
  %z = zext i1 %ok to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z)
  ret i32 0
}
