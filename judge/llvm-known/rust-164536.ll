; GlobalISel drops the mask of an i8 that `nuw` says didn't wrap, once the subtraction has 32 bits. The register's other bits then get
; into the result. Only -O0 selects instructions with GlobalISel.
; https://github.com/rust-lang/rust/issues/164536
target triple = "arm64-apple-macosx14.4.0"

define i64 @bytes(i8 %n) {
  %r = sub nuw nsw i8 63, %n
  %s = lshr i8 %r, 3
  %z = zext nneg i8 %s to i64
  ret i64 %z
}

; The same as our translator writes it, which promises nothing about the sum.
define i64 @plain(i8 %n) {
  %r = sub i8 63, %n
  %s = lshr i8 %r, 3
  %z = zext i8 %s to i64
  ret i64 %z
}
