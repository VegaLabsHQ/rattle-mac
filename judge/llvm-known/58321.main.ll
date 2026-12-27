target triple = "arm64-apple-macosx14.4.0"

declare i32 @f(i32)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"

; true if some y with the low n bits of %y has y * (y >>s 3) == r
define internal i1 @find(i32 %y, i32 %n, i32 %r) {
entry:
  %full = icmp eq i32 %n, 32
  br i1 %full, label %leaf, label %inner

leaf:
  %q = ashr i32 %y, 3
  %prod = mul i32 %y, %q
  %eq = icmp eq i32 %prod, %r
  ret i1 %eq

inner:
  %bit = shl i32 1, %n
  %y1 = or i32 %y, %bit
  %n1 = add i32 %n, 1
  %a = call i1 @try(i32 %y, i32 %n1, i32 %r)
  br i1 %a, label %yes, label %second

second:
  %b = call i1 @try(i32 %y1, i32 %n1, i32 %r)
  ret i1 %b

yes:
  ret i1 true
}

; prunes: with n bits of y fixed, the low n - 3 bits of the product are fixed
define internal i1 @try(i32 %y, i32 %n, i32 %r) {
entry:
  %check = icmp ugt i32 %n, 3
  %partial = icmp ult i32 %n, 32
  %both = and i1 %check, %partial
  br i1 %both, label %prune, label %go

prune:
  %m = sub i32 %n, 3
  %p2 = shl i32 1, %m
  %mask = sub i32 %p2, 1
  %q = ashr i32 %y, 3
  %prod = mul i32 %y, %q
  %diff = xor i32 %prod, %r
  %low = and i32 %diff, %mask
  %ok = icmp eq i32 %low, 0
  br i1 %ok, label %go, label %no

go:
  %res = call i1 @find(i32 %y, i32 %n, i32 %r)
  ret i1 %res

no:
  ret i1 false
}

define internal void @one(i32 %x) {
  %r = call i32 @f(i32 %x)
  %ok = call i1 @find(i32 0, i32 0, i32 %r)
  %z = zext i1 %ok to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z)
  ret void
}

define i32 @main() {
  call void @one(i32 0)
  call void @one(i32 12345)
  call void @one(i32 -1)
  ret i32 0
}
