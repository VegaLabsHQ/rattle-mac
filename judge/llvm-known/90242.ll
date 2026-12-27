; AArch64 GlobalISel (LoadStoreOpt) merges a store to G[i] and a store to G[1] into
; one 8-byte store at G[i], although i is unknown.
; https://github.com/llvm/llvm-project/issues/90242
target triple = "arm64-apple-macosx14.4.0"

@G = external global [10 x i32]

define void @f(i64 %0) {
  %2 = getelementptr [10 x i32], ptr @G, i64 0, i64 %0
  store i32 0, ptr %2, align 4
  store i32 0, ptr getelementptr inbounds ([10 x i32], ptr @G, i64 0, i64 1), align 4
  ret void
}
