; At -O0 AArch64 GlobalISel does not save the argument registers of a variadic
; win64cc (ms_abi) function on Darwin, so va_arg reads the wrong values.
; https://github.com/llvm/llvm-project/issues/54079
target triple = "arm64-apple-macosx14.4.0"

define win64cc void @copy_varargs(i32 %n, ptr %out, ...) {
entry:
  %ap = alloca ptr, align 8
  call void @llvm.va_start.p0(ptr %ap)
  br label %head

head:
  %i = phi i32 [ 0, %entry ], [ %next, %body ]
  %more = icmp slt i32 %i, %n
  br i1 %more, label %body, label %done

body:
  %cur = load ptr, ptr %ap, align 8
  %adv = getelementptr inbounds i8, ptr %cur, i64 8
  store ptr %adv, ptr %ap, align 8
  %v = load i32, ptr %cur, align 8
  %w = sext i32 %v to i64
  %slot = getelementptr inbounds i64, ptr %out, i32 %i
  store i64 %w, ptr %slot, align 8
  %next = add nsw i32 %i, 1
  br label %head

done:
  call void @llvm.va_end.p0(ptr %ap)
  ret void
}

declare void @llvm.va_start.p0(ptr)
declare void @llvm.va_end.p0(ptr)
