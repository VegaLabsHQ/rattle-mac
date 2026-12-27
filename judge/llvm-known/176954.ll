; The AArch64 lowering of a partial add reduction from 16 x i8 into 2 x i32 (made by the loop
; vectorizer) loses part of the sum. Only the total of the two result lanes is defined.
; https://github.com/llvm/llvm-project/issues/176954
target triple = "arm64-apple-macosx14.4.0"

declare <2 x i32> @llvm.experimental.vector.partial.reduce.add.v2i32.v16i32(<2 x i32>, <16 x i32>)
declare i32 @llvm.vector.reduce.add.v2i32(<2 x i32>)

define i32 @count(ptr %p, <2 x i32> %acc) {
  %v = load <16 x i8>, ptr %p, align 16
  %w = zext <16 x i8> %v to <16 x i32>
  %r = call <2 x i32> @llvm.experimental.vector.partial.reduce.add.v2i32.v16i32(<2 x i32> %acc, <16 x i32> %w)
  %s = call i32 @llvm.vector.reduce.add.v2i32(<2 x i32> %r)
  ret i32 %s
}
