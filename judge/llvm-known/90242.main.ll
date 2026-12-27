target triple = "arm64-apple-macosx14.4.0"

@G = global [10 x i32] zeroinitializer
declare void @f(i64)
declare i32 @printf(ptr, ...)
@line = private constant [31 x i8] c"%d %d %d %d %d %d %d %d %d %d\0A\00"

define internal void @run(i64 %i) {
entry:
  br label %fill

fill:
  %k = phi i64 [ 0, %entry ], [ %next, %fill ]
  %p = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 %k
  %t = trunc i64 %k to i32
  %v = add i32 %t, 100
  store i32 %v, ptr %p, align 4
  %next = add i64 %k, 1
  %end = icmp eq i64 %next, 10
  br i1 %end, label %go, label %fill

go:
  call void @f(i64 %i)
  %p0 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 0
  %v0 = load i32, ptr %p0, align 4
  %p1 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 1
  %v1 = load i32, ptr %p1, align 4
  %p2 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 2
  %v2 = load i32, ptr %p2, align 4
  %p3 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 3
  %v3 = load i32, ptr %p3, align 4
  %p4 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 4
  %v4 = load i32, ptr %p4, align 4
  %p5 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 5
  %v5 = load i32, ptr %p5, align 4
  %p6 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 6
  %v6 = load i32, ptr %p6, align 4
  %p7 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 7
  %v7 = load i32, ptr %p7, align 4
  %p8 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 8
  %v8 = load i32, ptr %p8, align 4
  %p9 = getelementptr inbounds [10 x i32], ptr @G, i64 0, i64 9
  %v9 = load i32, ptr %p9, align 4
  call i32 (ptr, ...) @printf(ptr @line, i32 %v0, i32 %v1, i32 %v2, i32 %v3, i32 %v4, i32 %v5, i32 %v6, i32 %v7, i32 %v8, i32 %v9)
  ret void
}

define i32 @main() {
  call void @run(i64 3)
  call void @run(i64 0)
  call void @run(i64 7)
  call void @run(i64 1)
  ret i32 0
}
