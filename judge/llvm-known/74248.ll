; AArch64 SelectionDAG: load, insertelement at a variable index and store become one
; byte store at that index, so an out-of-bounds index (which only makes the vector
; poison) writes memory outside of the vector.
; https://github.com/llvm/llvm-project/issues/74248
target triple = "arm64-apple-macosx14.4.0"

define void @insert_store_nonconst_index_not_known_valid_by_and(ptr %p, i8 zeroext %val, i32 %idx) {
  %x4 = load <16 x i8>, ptr %p, align 16
  %x6 = insertelement <16 x i8> %x4, i8 %val, i32 %idx
  store <16 x i8> %x6, ptr %p, align 16
  ret void
}
