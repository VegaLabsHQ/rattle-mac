# enter

C 가 부르는 Rattle 함수가 맞게 도는지, 특히 C 가 만든 스레드에서 확인한다. 규칙은 `runtime/README.md` 의 "C 가 부르는 호출" 에 있다. 값이 맞는 위치로 가는지는 `judge/csig` 가 확인한다.

```
node judge/enter/run.ts                    # 아래를 모두 (약 20초)
node judge/enter/run.ts threads library    # 이름을 준 것만
```

ThreadSanitizer 를 뺀 모두를 `-O1` 과 `-O3` 로 한 번씩 만들어 돌린다. 이 작업 트리의 도구 폴더가 있어야 한다. 그 안의 `vrc` 와 런타임은 지금 소스로 다시 만든다 (`chain/toolchain.ts` 의 `developmentVrc`).

| 부분 | 하는 일 |
|---|---|
| `official` | 공식 `tests/ffi` 의 `callbacks`, `threads`, `wide_results`, `two_words`. 콜백에서 다시 C 를 부르고, 코루틴 둘에서 부르고, 스레드 40,000개가 자기 스레드 로컬을 정리한다 |
| `threads` | 할당하는 비교 함수로 스레드 8개에서 `qsort`, 스레드 1,000개의 스레드 로컬과 힙, 스레드가 끝나는 중에 오는 호출, 프레임 크기 40가지 (16바이트에서 256 KiB) 의 스택 오버플로 |
| `race` | 같은 프로그램을 스택 오버플로만 빼고 ThreadSanitizer 로 |
| `library` | `main` 이 없는 라이브러리를 만들어 C 프로그램 둘에 연결한다: 공식 `tests/ffi/library` 의 것과, 스레드 둘이 동시에 처음 부르는 것. 내보낸 이름만 보이는지, 다시 만들어도 바이트가 같은지, 시그널을 건드리지 않는지도 본다 |
| `early` | 공식 `tests/ffi/early`: `main` 보다 먼저 온 호출은 이유를 쓰고 SIGILL 로 끝난다 |
| `allocator` | `#[global_allocator]` 가 없는 라이브러리는 그 이유를 말하는 빌드 오류다 |

공식 C 파일 둘은 맥에서 그대로 쓸 수 없어서 다시 쓴 파일이 `judge/suite/twins/` 에 있다.

- `callbacks_callers.c`: 공식 파일은 x86-64 의 레지스터 이름을 쓴다. 여기서는 ARM64 에서 지켜야 하는 레지스터 18개에 값을 넣고 확인한다. 스레드와 코루틴의 스택도 32 KiB 에서 8 MiB 로 늘렸다. 공식 구현은 이런 호출에 스택을 빌려주지만 우리는 부른 쪽의 스택에서 돌기 때문이다.
- `two_words_turns.c`: macOS 가 코루틴 함수를 선언하게 하는 정의만 더하고 공식 파일을 그대로 포함한다.
