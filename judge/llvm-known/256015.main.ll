target triple = "arm64-apple-macosx14.4.0"

; p[0], p[1] end one 16 KiB page and p[2], p[3] begin the next. Only one of the two pages is
; readable at a time; each fault swaps them and is counted. The order p0 p0 p1 p1 p2 p2 p3 p3
; changes page once, the order p0 p0 p1 p2 p1 p2 p3 p3 changes it three times.
declare <4 x i32> @f(ptr)
declare ptr @mmap(ptr, i64, i32, i32, i32, i64)
declare i32 @mprotect(ptr, i64, i32)
declare ptr @signal(i32, ptr)
declare void @_exit(i32)
declare i32 @printf(ptr, ...)

@base = internal global ptr null
@closed = internal global i64 1
@faults = internal global i32 0
@d = private constant [13 x i8] c"%u %u %u %u\0A\00"
@n = private constant [4 x i8] c"%d\0A\00"

define internal void @handler(i32 %sig) {
entry:
  %n = load volatile i32, ptr @faults
  %n1 = add i32 %n, 1
  store volatile i32 %n1, ptr @faults
  %many = icmp sgt i32 %n1, 16
  br i1 %many, label %die, label %swap
die:
  call void @_exit(i32 3)
  unreachable
swap:
  %b = load volatile ptr, ptr @base
  %c = load volatile i64, ptr @closed
  %o = xor i64 %c, 1
  %co = mul i64 %c, 16384
  %oo = mul i64 %o, 16384
  %cp = getelementptr i8, ptr %b, i64 %co
  %op = getelementptr i8, ptr %b, i64 %oo
  call i32 @mprotect(ptr %cp, i64 16384, i32 3)
  call i32 @mprotect(ptr %op, i64 16384, i32 0)
  store volatile i64 %o, ptr @closed
  ret void
}

define i32 @main() {
entry:
  %m = call ptr @mmap(ptr null, i64 32768, i32 3, i32 4098, i32 -1, i64 0)
  %mi = ptrtoint ptr %m to i64
  %bad = icmp eq i64 %mi, -1
  br i1 %bad, label %fail, label %ok
fail:
  ret i32 2
ok:
  store volatile ptr %m, ptr @base
  %p = getelementptr i8, ptr %m, i64 16376
  %p1 = getelementptr i8, ptr %m, i64 16380
  %p2 = getelementptr i8, ptr %m, i64 16384
  %p3 = getelementptr i8, ptr %m, i64 16388
  store i32 11, ptr %p
  store i32 22, ptr %p1
  store i32 33, ptr %p2
  store i32 44, ptr %p3
  ; SIGSEGV and SIGBUS
  call ptr @signal(i32 11, ptr @handler)
  call ptr @signal(i32 10, ptr @handler)
  %hi = getelementptr i8, ptr %m, i64 16384
  call i32 @mprotect(ptr %hi, i64 16384, i32 0)
  %v = call <4 x i32> @f(ptr %p)
  %a = extractelement <4 x i32> %v, i32 0
  %b = extractelement <4 x i32> %v, i32 1
  %c = extractelement <4 x i32> %v, i32 2
  %e = extractelement <4 x i32> %v, i32 3
  call i32 (ptr, ...) @printf(ptr @d, i32 %a, i32 %b, i32 %c, i32 %e)
  %n = load volatile i32, ptr @faults
  call i32 (ptr, ...) @printf(ptr @n, i32 %n)
  ret i32 0
}
