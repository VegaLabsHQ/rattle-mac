; What a random program needs of the runtime, for LLVM's interpreter of IR. That knows no system call, no threads and no pages, so
; these do as `runtime/` does with what it has: memory of `calloc`, and output byte by byte. A thread runs to its end where it is started.

target datalayout = "e-m:o-i64:64-i128:128-n32:64-S128-Fn32"
target triple = "arm64-apple-macosx14.4.0"

@byte = private constant [3 x i8] c"%c\00"
@open = private global i64 0

declare ptr @calloc(i64, i64)
declare i32 @printf(ptr, ...)
declare void @exit(i32) noreturn

define i64 @rattle_sys_write(i64 %file, i64 %address, i64 %size) {
  %from = inttoptr i64 %address to ptr
  %is.output = icmp eq i64 %file, 1
  br i1 %is.output, label %next, label %done
next:
  %i = phi i64 [ 0, %0 ], [ %after, %some ]
  %is.end = icmp eq i64 %i, %size
  br i1 %is.end, label %done, label %some
some:
  %at = getelementptr i8, ptr %from, i64 %i
  %value = load i8, ptr %at, align 1
  %wide = zext i8 %value to i32
  %written = call i32 (ptr, ...) @printf(ptr @byte, i32 %wide)
  %after = add i64 %i, 1
  br label %next
done:
  ret i64 %size
}

; As a shell tells of the signal: SIGILL for a panic, and SIGTRAP for the rest.
define void @rattle_abort(i32 %kind) noreturn {
  %is.panic = icmp eq i32 %kind, 0
  %status = select i1 %is.panic, i32 132, i32 133
  call void @exit(i32 %status)
  unreachable
}

; The start of a page. No program unmaps a part of what it has mapped and then uses the rest, so nothing has to be given back.
define ptr @rattle_map_pages(i64 %size) {
  %room = add i64 %size, 8192
  %start = call ptr @calloc(i64 1, i64 %room)
  %address = ptrtoint ptr %start to i64
  %below = sub i64 0, %address
  %skipped = and i64 %below, 4095
  %page = getelementptr i8, ptr %start, i64 %skipped
  ret ptr %page
}

define void @rattle_unmap_pages(ptr %start, i64 %size) {
  ret void
}

define ptr @rattle_remap_pages(ptr %start, i64 %size, i64 %new.size) {
  ret ptr null
}

; Calls the function with thread-locals that are those of a new thread. `run.ts` writes it for each program.
declare void @in_new_thread(ptr %entry, ptr %argument)

define i8 @rattle_spawn(ptr %entry, ptr %argument, i64 %size) {
  call void @in_new_thread(ptr %entry, ptr %argument)
  ret i8 1
}

; Nobody else runs, so nobody would wake it.
define void @rattle_wait(ptr %word, i32 %expected, i32 %has.timeout, i64 %nanoseconds) {
  ret void
}

define void @rattle_wake(ptr %word, i32 %count) {
  ret void
}

define ptr @rattle_enter(ptr %program) {
  %count = load i64, ptr @open, align 8
  %more = add i64 %count, 1
  store i64 %more, ptr @open, align 8
  ret ptr @open
}

define i32 @memcmp(ptr %a, ptr %b, i64 %size) {
  br label %next
next:
  %i = phi i64 [ 0, %0 ], [ %after, %same ]
  %is.end = icmp eq i64 %i, %size
  br i1 %is.end, label %equal, label %some
some:
  %at.a = getelementptr i8, ptr %a, i64 %i
  %at.b = getelementptr i8, ptr %b, i64 %i
  %in.a = load i8, ptr %at.a, align 1
  %in.b = load i8, ptr %at.b, align 1
  %is.same = icmp eq i8 %in.a, %in.b
  br i1 %is.same, label %same, label %other
same:
  %after = add i64 %i, 1
  br label %next
other:
  %wide.a = zext i8 %in.a to i32
  %wide.b = zext i8 %in.b to i32
  %difference = sub i32 %wide.a, %wide.b
  ret i32 %difference
equal:
  ret i32 0
}
