# 표준 라이브러리가 사용자 코드에 넘기는 참조

`RULES.md` 의 규칙 5 는 `unsafe` 가 없는 crate 의 함수에서 `&mut T` 와 `&T` 매개변수의 보장을 LLVM 에 알리게 한다. 그런 함수를 표준 라이브러리의 `unsafe` 코드가 부르면 (비교 함수, 클로저, 트레이트 메서드, `drop`) 소유권 검사기가 확인하지 못하므로, 라이브러리가 규칙을 지키는지 소스를 읽어 확인했다.

- **대상:** 공식 소스 `9493ee9075` 의 `core`, `alloc`, `std`, `os`, `heap` 과 `third_party/` 에서 이들이 쓰는 파일. 그리고 이 저장소의 `vrc/parts/heap`.
- **날짜와 방법:** 2026-12-27. 소스를 부분 여섯으로 나누어 읽고, 결과를 다시 두 번 반박해 보았다. 실행해 확인한 것이 아니라 읽어서 확인한 것이다. `unsafe` 가 없는 파일은 소유권 검사기가 확인하므로 검색만 했다.
- **결과:** 어기는 곳은 `Waker` 하나다. 이 타입에는 아무것도 알리지 않는다.

파일 이름은 crate 의 `src/` 아래 경로다. 공식 소스의 버전을 바꾸면 이 표를 다시 확인한다.

## 어기는 곳

| 파일 | 넘기는 것 | 이유 | 처리 |
|---|---|---|---|
| `core`: `task.rt`, `task/handle.rt` | `&Waker` | `Waker` 는 작업 `T` 를 포인터 하나 크기의 `MaybeUninit<NonNull<D>>` 안에 값으로 숨긴다. `T` 가 `AtomicUsize` 하나인 구조체면, `wake_by_ref(&self)` 가 `&Waker` 가 가리키는 바이트를 바꾼다. 타입만 보아서는 `UnsafeCell` 이 있는지 알 수 없다 | `core::task::handle::Handle` 이 값으로 들어 있는 타입은 `UnsafeCell` 이 있는 타입처럼 뺀다 (`src/references.rs` 의 `is_marked_by_name`) |

값을 다른 타입의 바이트로 숨기는 타입은 이것뿐이다. 공개된 `MaybeUninit<T>` 와 `Slot<T>` 는 `T` 가 타입에 남아 있어서 그 안을 볼 수 있다.

## 지키는 곳

### 슬라이스와 배열 (`core`)

| 파일 | 넘기는 것 | 받는 코드 | 지키는 이유 |
|---|---|---|---|
| `slice.rt`, `slice/{index,bounds,ends,arrays,patterns,picking}.rt` | 원소와 부분 슬라이스 | 인덱스, `get_mut`, `split_at_mut`, 슬라이스 패턴 | 부른 쪽이 빌려준 슬라이스를 나눈 것이고, 나눈 부분은 서로 겹치지 않는다 |
| `slice/{iter,parts,back_chunks,places}.rt` | `&mut T`, `&mut [T]`, `&T` | `iter_mut`, `chunks_mut`, `windows` 를 도는 코드 | 반복자가 남은 슬라이스에서 하나씩 떼어 주고, 준 것은 남은 슬라이스에 없다 |
| `slice/disjoint.rt`, `slice/disjoint/*.rt` | `[&mut T; N]`, `(&K, &mut V)` | `get_disjoint_mut` | 범위 안인지, 서로 겹치는지를 실행 중에 검사한다. 키와 값은 서로 다른 필드다 |
| `slice/{boundaries,split,split_mut}.rt` | `&T` 다음에 `&mut [T]` | `split_mut`, `chunk_by_mut` 의 조건 함수 | 조건 함수에 준 `&T` 는 슬라이스를 나누기 전에 끝난다 |
| `slice/{search,sortedness,traits}.rt`, `cmp.rt`, `cmp/blocks.rt` | `&T`, `&[T]` | `PartialEq`, `Ord`, `Hash`, 검색의 클로저 | 빌려준 슬라이스를 읽기만 한다 |
| `slice/sort/*.rt` | 원소의 `&T`, 지역 변수로 옮긴 원소의 `&T` | 비교 함수, 키 함수 | 비교하는 동안 쓰지 않는다. 옮긴 뒤 슬롯에 남은 바이트는 비교에 쓰지 않는다. 정렬하는 슬라이스는 `&mut` 로 빌렸으므로 비교 함수가 닿을 수 없다 |
| `slice/{slots,moves,edit,nested,views}.rt`, `slot.rt`, `mem/maybe_uninit.rt` | 같은 메모리를 다른 모양으로 본 참조 | `with_slots` 의 클로저, `Clone`, `Drop` | 받은 참조를 넘겨주고, 돌아올 때까지 원래 것을 쓰지 않는다. 빈 슬라이스의 주소도 정렬에 맞는다 |
| `array.rt`, `array/{iter,steps}.rt`, `simd/views.rt`, `option/*.rt` | 원소와 레인의 참조, 클로저의 `&mut F` | `map`, `from_fn`, `each_mut`, `Drop` | 값은 옮겨서 넘기고, 참조는 서로 다른 원소다 |

### 셀, 작업, `dyn` (`core`, `os`)

| 파일 | 넘기는 것 | 받는 코드 | 지키는 이유 |
|---|---|---|---|
| `core`: `cell/ref_cell.rt`, `cell/ref_cell/object.rt` | `&T`, `&mut T` | 가드를 쓰는 코드, `map`, `map_split`, `replace_with` 의 클로저 | 가드가 있는 동안 빌림 표시가 다른 빌림을 막는다. 표시는 빌려준 값과 다른 필드다 |
| `core`: `cell/{once_cell,lazy_cell}.rt`, `sync/{set_once,keyed_once}.rt` | `&T` | 값을 읽는 코드 | 비어 있을 때 한 번만 쓰고, 그때는 참조가 없다 |
| `core`: `task.rt`, `task/handle.rt` | `&mut T` | `Task::wake`, `Drop` | `Waker` 를 값으로 받았거나 `&mut` 로 빌렸으므로 다른 참조가 없다 |
| `core`: `any.rt`, `any/unknown.rt`, `object.rt`, `object/hidden.rt` | `dyn` 을 연 `&T`, `&mut T` | 트레이트 메서드, `downcast_mut` | 원래 빌림과 주소와 수명이 같다 |
| `os`: `thread_local.rt` | `&T`, 끝날 때의 `&mut T` | `LocalKey::with` 의 클로저, `Drop` | 빌려준 동안에는 값을 바꾸지 않는다. 스레드가 끝날 때는 지역 변수로 옮긴 뒤 `drop` 을 부른다 |

### 할당과 `Box`, `Vec` (`alloc`, `heap`)

| 파일 | 넘기는 것 | 받는 코드 | 지키는 이유 |
|---|---|---|---|
| `vec.rt`, `vec/{buffer,block,into_iter,drain}.rt` | `&[T]`, `&mut [T]` | 역참조, 반복자 | `Vec` 의 빌림에 묶여 있고, 길이까지는 초기화되어 있다 |
| `vec/{removing,replacing,gap}.rt` | `&mut T`, `dedup_by` 의 `&mut T` 둘 | `retain_mut`, `extract_if`, `pop_if`, `dedup_by` | 원소를 옮기거나 버리는 것은 클로저가 돌아온 뒤다. 두 원소는 서로 다른 슬롯이다 |
| `vec/{editing,growing,extending,fallible}.rt` | `&T`, `&mut I` | `Clone`, `Iterator::next` | 버퍼는 복제나 반복을 시작하기 전에 늘린다. 반복자는 `Vec` 에 닿을 수 없다 |
| `vec.rt`, `vec/{gap,into_iter,drain}.rt`, `boxed.rt`, `pin.rt`, `object.rt` | `&mut T` | `Drop` | 길이를 먼저 줄이고, 메모리는 `drop` 이 돌아온 뒤에 해제한다. `panic` 은 프로그램을 끝내므로 중간 상태가 보이지 않는다 |
| `boxed.rt`, `boxed/slice.rt`, `pin.rt`, `object/*.rt` | `&T`, `&mut T`, `&mut F` | 역참조, 비교, `Fn`, `Iterator`, `dyn` 메서드 | `Box` 의 빌림에 묶여 있다. `Pin<&mut T>` 에는 아무것도 알리지 않는다 |
| `vec/buffer.rt`, `boxed.rt` | 할당기의 `&A` | `Allocator` 의 메서드 | 호출하는 동안 할당기를 바꾸지 않는다. `Allocator` 는 `unsafe` 트레이트라서 구현하는 crate 에는 언제나 `unsafe` 가 있다 |
| `heap`, `vrc/parts/heap` | 참조 없음 | 없음 | 포인터만 다룬다. 해제한 블록에만 목록의 포인터를 쓴다 |

### 컬렉션 (`std`)

| 파일 | 넘기는 것 | 받는 코드 | 지키는 이유 |
|---|---|---|---|
| `collections/linked_list/*.rt` | `&T`, `&mut T` | `iter_mut`, `extract_if` | 노드 하나를 한 번만 준다. 링크는 값과 다른 필드다 |
| `collections/hash_map/*.rt`, `hash_set/*.rt` | `&K`, `(&K, &mut V)` | `Eq`, `Hash`, `retain`, `extract_if`, `get_disjoint_mut` | 표를 옮기는 것은 비교와 해시가 끝난 뒤다. 같은 슬롯을 두 번 주지 않는지 실행 중에 검사하므로 `Eq` 나 `Hash` 가 틀려도 지킨다 |
| `collections/btree_map/*.rt`, `focus.rt` | `&K`, `(&K, &mut V)` | `Ord`, `range_mut`, `entry` | 키와 값은 서로 다른 배열이다. 원소를 옮기는 것은 비교가 끝난 뒤다. `entry` 에 함께 있는 트리의 포인터는 값을 버린 뒤에만 쓴다 |
| `collections/vec_deque/*.rt` | `&T`, `&mut [T]` 둘 | `retain_mut`, `as_mut_slices` | 두 슬라이스는 `split_at_mut` 으로 나눈다 |
| `collections/binary_heap/*.rt`, `slice/{sort,cached_keys}.rt` | `&T` | `Ord::cmp`, 키 함수 | 비교하는 동안 쓰지 않는다 |

### 공유와 스레드 (`std`)

| 파일 | 넘기는 것 | 받는 코드 | 지키는 이유 |
|---|---|---|---|
| `rc.rt`, `sync/arc.rt`, `rc/object/*.rt`, `sync/arc/object/*.rt`, `shared.rt` | `&T`, `&mut T` | 역참조, 비교, `get_mut`, `make_mut`, `Drop` | `&mut T` 는 소유자와 `Weak` 가 하나뿐일 때만 준다. `drop` 이 도는 동안 메모리를 해제하지 않는다 |
| `sync/{mutex,rw_lock,keyed_mutex,once_lock}.rt`, `sync/mutex/*.rt` | `&mut T`, `&T` | 가드를 쓰는 코드, `wait_while` 의 클로저 | 잠금을 잡은 동안에만 준다. 기다리느라 잠금을 풀 때는 가드를 값으로 받는다 |
| `thread.rt`, `thread/{scoped,local_key}.rt`, `thread/scoped/*.rt` | `&Scope`, `&T` | `thread::scope` 의 클로저, 스레드의 함수 | 다른 스레드가 바꾸는 수는 `Scope` 안이 아니라 따로 있는 지역 변수다. 스레드가 모두 끝난 뒤에 함수가 돌아온다 |
| `panic/hook.rt`, `task.rt` | `&PanicHookInfo`, `&Arc<W>` | 패닉 훅, `Wake` | 훅이 도는 동안 값이 남아 있고, 그 뒤에는 프로그램이 끝난다 |

### 입출력과 문자열 (`std`)

| 파일 | 넘기는 것 | 받는 코드 | 지키는 이유 |
|---|---|---|---|
| `fmt/*.rt`, `io/*.rt` | `&mut Formatter`, `&mut [u8]`, `&str` | `Display`, `Write`, `Read` | 대부분 `unsafe` 가 없는 코드다. 문자열은 쓰기가 끝난 지역 버퍼의 것이다 |
| `io/vectored/slices.rt` | `&[u8]`, `&mut [u8]` | `read_vectored`, `write_vectored` | 빌린 슬라이스에서 만들고 그 수명을 따른다 |
| `env.rt`, `ffi/c_string.rt`, `string.rt`, `error/unproved.rt`, `any.rt` | `&[u8]`, `&str`, `&mut T` | 부른 코드, `downcast_mut` | 아무도 바꾸지 않는 메모리이거나, 원래 빌림과 주소와 수명이 같다 |

## `requires` 를 어기면 규칙도 어기는 안전한 함수

증명하지 않은 빌드에서는 안전한 함수의 `requires` 를 아무도 확인하지 않는다. 아래 함수에 맞지 않는 값을 주면 범위 밖의 참조나 겹치는 참조가 생긴다. 이런 호출은 규칙을 어긴 것이다 (`RULES.md` 의 "참조의 보장"). 라이브러리 안의 호출은 조건을 지킨다.

| 함수 | 확인하지 않는 것 |
|---|---|
| `vec::at`, `vec::at_mut`, `SliceIndex::index` | 인덱스가 길이보다 작은지. `.rs` 파일에서도 같다 |
| 슬라이스의 인덱스, `split_at`, `split_at_mut` (`.rt` 파일) | 범위. `.rs` 파일이 쓰는 것은 실행 중에 검사한다 |
| `vec::extend_from_own`, `slot::Slots` 의 `at`, `put`, `take`, `into_vec` | 범위와 용량 |
| `core::slice` 의 `move_within`, `move_from`, `copy_from`, `values_mut` | 길이, 그리고 슬롯이 차 있는지. `move_within` 뒤에 두 슬롯을 모두 꺼내면 소유자가 둘이 된다 |
| `core::slice` 의 정렬에 쓰는 함수 (`sift_down`, `sort_stably`), `core::patterns` 의 `take` | 인덱스와 버퍼의 크기 |
| `alloc::Gap` 의 `first_mut`, `drop_first`, `keep_first` | 남은 원소가 있는지 |
| `Clone::clone_in_bulk`, `fill_in_bulk` 를 직접 구현한 `.rt` 파일 | `true` 를 돌려주었을 때 정말 모두 채웠는지 |

`os::linux` 의 함수 여럿도 버퍼의 길이를 확인하지 않지만, 리눅스에서만 쓴다.
