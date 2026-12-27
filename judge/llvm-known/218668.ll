; The AArch64 backend (SelectionDAG) builds the any-overflow mask of a <32 x i8>
; add.with.overflow from the sum instead of from the overflow comparison.
; https://github.com/llvm/llvm-project/issues/218668
target triple = "arm64-apple-macosx14.4.0"

declare { <32 x i8>, <32 x i1> } @llvm.uadd.with.overflow.v32i8(<32 x i8>, <32 x i8>)

define i32 @safe_uadd(ptr %r, ptr %a, ptr %b) {
  %x = load <32 x i8>, ptr %a, align 32
  %y = load <32 x i8>, ptr %b, align 32
  %p = call { <32 x i8>, <32 x i1> } @llvm.uadd.with.overflow.v32i8(<32 x i8> %x, <32 x i8> %y)
  %s = extractvalue { <32 x i8>, <32 x i1> } %p, 0
  %o = extractvalue { <32 x i8>, <32 x i1> } %p, 1
  %m = bitcast <32 x i1> %o to i32
  %c = icmp ne i32 %m, 0
  br i1 %c, label %overflow, label %ok

overflow:
  ret i32 1

ok:
  store <32 x i8> %s, ptr %r, align 32
  ret i32 0
}

declare { <32 x i8>, <32 x i1> } @llvm.sadd.with.overflow.v32i8(<32 x i8>, <32 x i8>)

define i32 @safe_sadd(ptr %r, ptr %a, ptr %b) {
  %x = load <32 x i8>, ptr %a, align 32
  %y = load <32 x i8>, ptr %b, align 32
  %p = call { <32 x i8>, <32 x i1> } @llvm.sadd.with.overflow.v32i8(<32 x i8> %x, <32 x i8> %y)
  %s = extractvalue { <32 x i8>, <32 x i1> } %p, 0
  %o = extractvalue { <32 x i8>, <32 x i1> } %p, 1
  %m = bitcast <32 x i1> %o to i32
  %c = icmp ne i32 %m, 0
  br i1 %c, label %overflow, label %ok

overflow:
  ret i32 1

ok:
  store <32 x i8> %s, ptr %r, align 32
  ret i32 0
}
