; The AArch64 backend drops the doubling: add of a zero extended vector to itself before
; an add reduction is selected as ushll #0 instead of ushll #1.
; https://github.com/llvm/llvm-project/issues/76769
target triple = "arm64-apple-macosx14.4.0"

declare i32 @llvm.vector.reduce.add.v4i32(<4 x i32>)

define i32 @f(ptr %0) {
  %2 = load <4 x i8>, ptr %0, align 8
  %3 = zext <4 x i8> %2 to <4 x i32>
  %4 = add <4 x i32> %3, %3
  %5 = call i32 @llvm.vector.reduce.add.v4i32(<4 x i32> %4)
  ret i32 %5
}
