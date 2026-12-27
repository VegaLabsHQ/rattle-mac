; With pac-ret+pc and speculative load hardening both the PAuthLR epilogue and the hardening
; pass use x16, so SP is masked with a code address instead of the taint mask.
; https://github.com/llvm/llvm-project/issues/78174
target triple = "arm64-apple-macosx14.4.0"

declare ptr @llvm.returnaddress(i32 immarg)

define i32 @f(ptr %sink) #0 {
  %r = call ptr @llvm.returnaddress(i32 0)
  store volatile ptr %r, ptr %sink, align 8
  ret i32 0
}

attributes #0 = { speculative_load_hardening "sign-return-address"="non-leaf" "sign-return-address-key"="a_key" "branch-protection-pauth-lr"="true" }
