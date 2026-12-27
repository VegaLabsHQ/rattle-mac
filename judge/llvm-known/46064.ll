; An unused relaxed atomic exchange is turned into a plain atomic store (InstCombine),
; so a later acquire fence no longer synchronizes with the release RMW that was read.
; With foo and bar run concurrently, foo == 0 together with bar == 0 is forbidden.
; https://github.com/llvm/llvm-project/issues/46064
target triple = "arm64-apple-macosx14.4.0"

define i64 @foo(ptr %x, ptr %y) {
  %old = atomicrmw xchg ptr %x, i64 42 monotonic, align 8
  fence acquire
  %v = load atomic i64, ptr %y monotonic, align 8
  ret i64 %v
}

define i64 @bar(ptr %x, ptr %y) {
  store atomic i64 1, ptr %y monotonic, align 8
  %old = atomicrmw add ptr %x, i64 1 release, align 8
  ret i64 %old
}
