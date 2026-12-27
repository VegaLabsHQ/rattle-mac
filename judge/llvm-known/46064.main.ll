target triple = "arm64-apple-macosx14.4.0"

declare i64 @foo(ptr, ptr)
declare i64 @bar(ptr, ptr)
declare i32 @printf(ptr, ...)
declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(ptr, ptr)
declare i32 @sched_yield()

@x = global i64 0, align 128
@y = global i64 0, align 128
@go = global i32 0, align 128
@done = global i32 0, align 128
@barres = global i64 0, align 128
@line = private constant [16 x i8] c"forbidden %lld\0A\00"

define internal void @wait(ptr %flag, i32 %want) {
entry:
  br label %loop
loop:
  %n = phi i32 [ 0, %entry ], [ %n1, %spin ], [ 0, %yield ]
  %v = load atomic i32, ptr %flag acquire, align 4
  %eq = icmp eq i32 %v, %want
  br i1 %eq, label %out, label %spin
spin:
  %n1 = add i32 %n, 1
  %many = icmp ugt i32 %n1, 10000
  br i1 %many, label %yield, label %loop
yield:
  %r = call i32 @sched_yield()
  br label %loop
out:
  ret void
}

define internal ptr @worker(ptr %arg) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 1, %entry ], [ %next, %loop ]
  call void @wait(ptr @go, i32 %i)
  %r = call i64 @bar(ptr @x, ptr @y)
  store i64 %r, ptr @barres, align 8
  store atomic i32 %i, ptr @done release, align 4
  %next = add i32 %i, 1
  %more = icmp sle i32 %next, 200000
  br i1 %more, label %loop, label %out
out:
  ret ptr null
}

define i32 @main() {
entry:
  %t = alloca ptr, align 8
  %c = call i32 @pthread_create(ptr %t, ptr null, ptr @worker, ptr null)
  %ok = icmp eq i32 %c, 0
  br i1 %ok, label %loop, label %fail
loop:
  %i = phi i32 [ 1, %entry ], [ %next, %loop ]
  %bad = phi i64 [ 0, %entry ], [ %bad1, %loop ]
  store atomic i64 0, ptr @x monotonic, align 8
  store atomic i64 0, ptr @y monotonic, align 8
  store atomic i32 %i, ptr @go release, align 4
  %f = call i64 @foo(ptr @x, ptr @y)
  call void @wait(ptr @done, i32 %i)
  %b = load i64, ptr @barres, align 8
  %f0 = icmp eq i64 %f, 0
  %b0 = icmp eq i64 %b, 0
  %both = and i1 %f0, %b0
  %inc = zext i1 %both to i64
  %bad1 = add i64 %bad, %inc
  %next = add i32 %i, 1
  %more = icmp sle i32 %next, 200000
  br i1 %more, label %loop, label %out
out:
  %th = load ptr, ptr %t, align 8
  %j = call i32 @pthread_join(ptr %th, ptr null)
  %p = call i32 (ptr, ...) @printf(ptr @line, i64 %bad1)
  ret i32 0
fail:
  ret i32 1
}
