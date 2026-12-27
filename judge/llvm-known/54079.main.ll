target triple = "arm64-apple-macosx14.4.0"

declare win64cc void @copy_varargs(i32, ptr, ...)
declare i32 @printf(ptr, ...)
@line = private constant [6 x i8] c"%lld\0A\00"

define i32 @main() {
entry:
  %buf = alloca [16 x i64], align 8
  call void @llvm.memset.p0.i64(ptr %buf, i8 -1, i64 128, i1 false)
  call win64cc void (i32, ptr, ...) @copy_varargs(i32 16, ptr %buf, i32 0, i32 1, i32 2, i32 3, i32 4, i32 5, i32 6, i32 7, i32 8, i32 9, i32 10, i32 11, i32 12, i32 13, i32 14, i32 15)
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next, %loop ]
  %p = getelementptr inbounds i64, ptr %buf, i64 %i
  %v = load i64, ptr %p, align 8
  call i32 (ptr, ...) @printf(ptr @line, i64 %v)
  %next = add i64 %i, 1
  %end = icmp eq i64 %next, 16
  br i1 %end, label %exit, label %loop

exit:
  ret i32 0
}

declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)
