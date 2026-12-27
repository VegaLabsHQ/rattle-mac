; The machine combiner's gather-lane pattern (getGatherLanePattern) takes lane loads from earlier
; basic blocks and moves them past calls that write the loaded memory.
; https://github.com/llvm/llvm-project/issues/256020
target triple = "arm64-apple-macosx14.4.0"

declare void @next(ptr, ptr)

define void @read(ptr %out, ptr %r) {
start:
  %slot = alloca [8 x i8], align 4
  %val = getelementptr inbounds i8, ptr %slot, i64 4
  br label %call0
call0:
  call void @next(ptr %slot, ptr %r)
  %st0 = load i8, ptr %slot, align 4
  %ok0 = icmp eq i8 %st0, 0
  br i1 %ok0, label %got0, label %fail
got0:
  %v0 = load i32, ptr %val, align 4
  %x0 = insertelement <4 x i32> poison, i32 %v0, i64 0
  br label %call1
call1:
  call void @next(ptr %slot, ptr %r)
  %st1 = load i8, ptr %slot, align 4
  %ok1 = icmp eq i8 %st1, 0
  br i1 %ok1, label %got1, label %fail
got1:
  %v1 = load i32, ptr %val, align 4
  %x1 = insertelement <4 x i32> %x0, i32 %v1, i64 1
  br label %call2
call2:
  call void @next(ptr %slot, ptr %r)
  %st2 = load i8, ptr %slot, align 4
  %ok2 = icmp eq i8 %st2, 0
  br i1 %ok2, label %got2, label %fail
got2:
  %v2 = load i32, ptr %val, align 4
  %x2 = insertelement <4 x i32> %x1, i32 %v2, i64 2
  br label %call3
call3:
  call void @next(ptr %slot, ptr %r)
  %st3 = load i8, ptr %slot, align 4
  %ok3 = icmp eq i8 %st3, 0
  br i1 %ok3, label %got3, label %fail
got3:
  %v3 = load i32, ptr %val, align 4
  %x3 = insertelement <4 x i32> %x2, i32 %v3, i64 3
  br label %done
done:
  store <4 x i32> %x3, ptr %out, align 4
  ret void
fail:
  ret void
}
