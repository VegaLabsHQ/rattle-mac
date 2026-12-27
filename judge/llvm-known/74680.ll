; Machine copy propagation removes "mov w8, w0" after the wider copy "mov x8, x0",
; so the jump table is indexed with the unspecified upper 32 bits of the i32 argument.
; https://github.com/llvm/llvm-project/issues/74680
target triple = "arm64-apple-macosx14.4.0"

define i1 @foo(i32 %self.0.val, i8 %self.4.val) "frame-pointer"="non-leaf" {
start:
  switch i32 %self.0.val, label %bb2 [
    i32 0, label %bb9
    i32 1, label %bb4
    i32 2, label %bb5
    i32 3, label %bb1
  ]

bb2:
  unreachable

bb4:
  br label %bb9

bb5:
  br label %bb9

bb1:
  %trunc.not = icmp eq i8 %self.4.val, 0
  br label %bb9

bb9:
  %r = phi i1 [ true, %bb5 ], [ true, %bb4 ], [ false, %start ], [ %trunc.not, %bb1 ]
  ret i1 %r
}
