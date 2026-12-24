# csig

Rattle 이 C 함수를 부르는 것과 C 가 Rattle 함수를 부르는 것이 맞는지 판정한다. 서명이 틀리면 오류 없이 쓰레기 값이 오기 때문에, 값마다 C 쪽이 확인한다. 기준은 고정한 Apple clang `-O2` 가 같은 C 선언에서 만든 코드다.

```
node judge/csig/run.ts [--count 수] [--seed 수]                    # 아래를 모두
node judge/csig/run.ts --direction out --count 50000 --seed 1      # Rattle 이 C 를 부르는 무작위 서명만
node judge/csig/run.ts --direction in --count 50000 --seed 1       # C 가 Rattle 을 부르는 무작위 서명만
node judge/csig/run.ts --objc                                      # Objective-C 메시지만
```

프로그램은 `-O1` 과 `-O3` 로 한 번씩 만들어 돌린다. 이 작업 트리의 도구 폴더 (`node chain/patched.ts` 가 만드는 `build/toolchain/`) 가 있어야 하고, 번역기는 지금 소스로 다시 빌드한다.

| 부분 | 하는 일 |
|---|---|
| `control` | 두 방향에서 일부러 틀리게 선언한 함수를 부르고, 지켜야 하는 레지스터를 바꾸는 함수 19개를 부른다. 하나라도 알아채지 못하면 실패다. 이 판정 도구가 틀린 호출을 놓치지 않는다는 증거다 |
| `out` | 무작위 서명의 C 함수를 부른다. 매개변수는 0개에서 12개고, 3분의 1은 함수 포인터로, 약 6분의 1은 가변 인자 함수로 부른다 |
| `in` | C 가 무작위 서명의 Rattle 함수를 부른다. 3분의 2는 내보낸 이름으로, 3분의 1은 함수 포인터로 부르고, 두 번에 한 번은 C 가 만든 스레드에서 부른다. 부르기 전에 x19 부터 x29, d8 부터 d15 에 무작위 값을 넣고 돌아온 뒤 그대로인지 확인한다 |
| `objc` | Objective-C 메시지의 서명 84개를 진짜 `objc_msgSend` 로 보낸다. macOS 의 프레임워크가 쓰는 타입 16가지 (정수, 실수, `CGRect`, `NSRange`, `MTLRegion` 등) 가 저마다 결과, 첫 매개변수, 레지스터가 하나 남은 위치, 스택에 온다. 받는 메서드가 모든 바이트를 적고, clang 이 보낸 같은 메시지와 비교한다 |
| `official` | 공식 `tests/ffi` 의 `values`, `libc`, `transparent` |
| `variadic` | `vrc/config/variadic.json` 이 SDK 의 선언과 같다 |

- 프로그램 하나에 서명이 500개다. 위치마다 타입의 종류 58가지를 카드처럼 섞어 나눠 주므로 500개마다 모든 종류가 모든 위치에 한 번 이상 나온다. 그래서 50,000개면 100번 이상이다. 끝에 그 표를 출력한다.
- 값은 부를 때마다 C 쪽이 새로 만든다. 레지스터보다 작은 수는 윗비트에 무작위 비트를 채워 넘기고 돌려받는다. 넓히는 것을 빠뜨리면 그 비트가 보인다.
- 실패하면 `f12: the argument 3 is another` 처럼 함수의 번호가 나온다. 소스는 `build/csig/out/csig<번호>/` 의 `main.rt` 와 `main.c` 에 남는다. 같은 `--seed` 면 언제나 같은 프로그램이다.
- 시간 (M5 Pro 15코어): 방향마다 2,000개 10초, 50,000개 약 2분 20초.
