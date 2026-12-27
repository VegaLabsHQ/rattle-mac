target triple = "arm64-apple-macosx14.4.0"

declare i8 @f(i32)
declare i32 @g()
declare i32 @llvm.fshr.i32(i32, i32, i32)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"

; 1 if r is trunc(fshr(1, x, k)) for some k in 0..31
define i32 @member(i8 %r, i32 %x) {
entry:
  br label %loop
loop:
  %k = phi i32 [ 0, %entry ], [ %k.next, %loop ]
  %found = phi i1 [ false, %entry ], [ %found.next, %loop ]
  %v = call i32 @llvm.fshr.i32(i32 1, i32 %x, i32 %k)
  %t = trunc i32 %v to i8
  %eq = icmp eq i8 %t, %r
  %found.next = or i1 %found, %eq
  %k.next = add i32 %k, 1
  %done = icmp eq i32 %k.next, 32
  br i1 %done, label %exit, label %loop
exit:
  %z = zext i1 %found.next to i32
  ret i32 %z
}

define i32 @main() {
  %a = call i8 @f(i32 1079001153)
  %am = call i32 @member(i8 %a, i32 1079001153)
  %p0 = call i32 (ptr, ...) @printf(ptr @line, i32 %am)
  %anz = icmp ne i8 %a, 0
  %az = zext i1 %anz to i32
  %p1 = call i32 (ptr, ...) @printf(ptr @line, i32 %az)
  %b = call i8 @f(i32 0)
  %bm = call i32 @member(i8 %b, i32 0)
  %p2 = call i32 (ptr, ...) @printf(ptr @line, i32 %bm)
  %c = call i32 @g()
  %cc = icmp ult i32 %c, 1348415390
  %cz = zext i1 %cc to i32
  %p3 = call i32 (ptr, ...) @printf(ptr @line, i32 %cz)
  ret i32 0
}
