# platform

macOS 가 아닌 플랫폼에서 남은 일과 지금까지 확인한 것이다. 여기 있는 플랫폼은 아직 지원하지 않는다. 나중에 지원할 때 번역기를 다시 쓰지 않아도 되는지만 확인한다.

| 플랫폼 | 지금 되는 것 | 확인하는 명령 |
|---|---|---|
| iOS, iOS 시뮬레이터 | `vrc build` 가 라이브러리를 만들고, Swift 앱에 연결되고 서명된다. 실행은 아직 확인하지 않았다 | `node platform/ios/run.ts` (판정 항목 `ios`) |
| Android, Windows (ARM64, x86-64), Linux (x86-64), PlayStation 5 | LLVM 23.1.1 이 우리 IR 을 오브젝트로 컴파일한다. 연결과 실행은 하지 않는다 | `node judge/ir-spelling/run.ts --seeds 1..20` (판정 항목 `ir-spelling`), `cargo test -p translate target` |

플랫폼마다 다른 값은 `translate/src/target.rs` 의 표 하나에 있다: LLVM 의 이름 (트리플), 프로세서, 페이지 크기, 변수의 최대 정렬, 반복문에서 잠깐 기다리는 명령, 바이트 테이블을 찾는 명령, C 가 값을 넘기는 규칙. 새 플랫폼은 이 표에 한 줄을 더하는 것부터 시작한다.

## 모든 플랫폼에 남은 일

- **`cfg` 값.** 공식 컴파일러의 패치 (`patches/0001-target-cfg.patch`) 는 `aarch64-macos` 와 원래의 x86-64 Linux 만 안다. 그래서 iOS 도 지금은 macOS 의 값을 받는다: `cfg(target_os = "macos")` 가 참이고 `cfg(target_os = "ios")` 는 거짓이다. 플랫폼을 지원할 때 패치에 값을 더한다.
- **C 규칙.** 구조체와 작은 정수를 넘기는 방법이 플랫폼마다 다르다. `translate/src/c/form.rs` 에는 Apple 의 ARM64 규칙만 있고, 규칙이 다른 플랫폼에서 C 를 부르거나 C 가 부르는 프로그램은 함수 이름이 있는 빌드 오류다. `translate/tests/crossing.rs` 의 `types_are_those_of_clang` 이 타입 약 70개의 IR 을 clang 의 출력과 비교한다. 지금은 macOS 로 고정되어 있으므로, 번역기와 clang 양쪽에 그 플랫폼을 넘기도록 이 테스트를 고치면 새 규칙이 맞는지 알 수 있다.
- **변수의 최대 크기.** `translate/src/emit.rs` 의 한도 4 GB 는 ARM64 의 주소 계산 (`adrp`) 이 닿는 거리다. x86-64 의 기본 방식은 2 GB 까지만 닿으므로, x86-64 를 시작할 때 이 값을 `target.rs` 로 옮긴다.
- **런타임.** `runtime/` 은 Apple 의 함수를 부른다 (`vm_map`, `os_sync_wait_on_address`, `_tlv_atexit`, `getattrlistbulk`, 이름이 `_np` 로 끝나는 pthread 함수). 표준 라이브러리는 Linux 의 시스템 호출을 부르고 `runtime/calls.c` 가 그것에 답한다.

## iOS

`vrc.json` 의 `target` 에 `aarch64-ios` 나 `aarch64-ios-simulator` 를, `minimumSystem` 에 17.4 이상을 적는다. 17.4 는 런타임이 쓰는 대기 함수 `os_sync_wait_on_address` 가 처음 생긴 버전이다. iOS 앱의 `main` 은 UIKit 의 것이므로 `main` 이 없는 라이브러리만 만들 수 있다 (`vrc/README.md` 의 "라이브러리"). `vrc test`, `vrc run`, `vrc prove --program` 은 이 맥에서 도는 프로그램이 필요하므로 오류다.

`platform/ios/run.ts` 가 하는 일:

1. `ios/library/` 를 macOS, iOS, 시뮬레이터용으로 두 최적화 수준에서 만든다.
2. 라이브러리가 부르는 시스템 함수가 모두 iOS SDK 의 공개 헤더에 있고 17.4 부터 쓸 수 있는지 clang 으로 확인한다. Apple 은 비공개 함수를 부르는 앱을 받지 않는다.
3. 가변 인자 함수의 목록 (`vrc/config/variadic.json`, macOS SDK 에서 만든다) 이 iOS SDK 에도 맞는지 확인한다.
4. 창이 없는 Swift 앱을 연결하고 임시로 서명한다. 앱이 부르는 함수는 스레드 하나, 파일 하나, 스레드 로컬 하나를 쓰고 수를 돌려준다.
5. 같은 앱을 macOS 에서 실행해 값을 비교한다. `main` 이 Swift 의 것인 프로그램에서 라이브러리가 맞게 도는지 확인하는 것이다.
6. 이 맥에 iOS 시뮬레이터 런타임이 있으면 시뮬레이터에서도 실행한다. 없으면 받지 않고 그렇다고 출력한다. **2026-12-24 현재 런타임이 없어서 이 단계는 한 번도 돌지 않았다.** 판정 항목 `ios` 에는 이 단계가 없다. 저장된 결과가 런타임이 있는지와 관계없이 쓰이기 때문이다.

iOS SDK 는 `node pins/ios.ts` 가 만든 사본을 쓴다. macOS 용 빌드에는 필요 없지만, `vrc` 의 테스트가 iOS 용 라이브러리도 만들어 보므로 판정 항목 `units` 에는 필요하다.

남은 일:

- **먼저 할 일: 시뮬레이터에서 실행한다.** `xcodebuild -downloadPlatform iOS` 로 런타임을 받고 (수 GB) `node platform/ios/run.ts simulator` 를 돌린다. 실제 기기에서 실행하려면 개발자 계정의 서명이 필요하다.
- `cfg(target_os = "ios")` 를 패치에 더한다.
- 프로세서는 clang 이 iOS 17.4 에서 고르는 `apple-a7` 이다. 최소 버전을 올리면 더 새 프로세서로 올려 빠른 명령 (LSE 원자적 연산 등) 을 쓸 수 있다.

## Android

- 실행 파일의 형식이 ELF 다. 심볼, 링크 옵션, 디버그 정보를 넣는 방법이 Mach-O 와 다르다.
- 스레드와 스레드 로컬은 bionic (Android 의 C 라이브러리) 의 것이다. 스레드가 끝날 때의 정리, 스택의 범위, futex 대기를 이것으로 다시 쓴다.
- 페이지가 4 KB 인 기기와 16 KB 인 기기가 모두 있다. 스택의 가드를 건너뛰지 않는 검사는 작은 쪽인 4 KB 마다 하도록 표에 적었다. 연결할 때는 세그먼트를 16 KB 로 정렬해야 하고, 런타임의 `HOST_PAGE` 는 실행 중에 물어야 한다.
- C 규칙은 ARM64 Linux 의 것이다. Apple 과 구조체 배치와 가변 인자가 다르다: 가변 인자도 레지스터로 가고, 스택의 작은 인자가 8바이트씩 차지하고, 작은 정수를 부른 쪽이 넓혀 주지 않는다.

## Windows

- 표준 라이브러리의 Linux 시스템 호출을 Win32 로 답하는 C 코드가 필요하다. 비슷한 코드의 보고된 크기로 보아 약 3,000줄이다.
- 구조체를 넘기는 규칙이 x86-64 와 ARM64 에서 저마다 다르다.
- 오브젝트의 형식이 COFF 다. 여러 모듈에 사본이 있는 함수 (`linkonce_odr`) 와 밖에서 보이지 않는 심볼 (`hidden`) 을 COFF 의 방식으로 바꿔야 하는지는 연결해 보아야 안다. 큰 스택 프레임의 검사도 마찬가지다.

## 콘솔

- IR 이나 오브젝트를 제조사의 도구 체인에 넘기는 방식이다. 그 도구 체인은 자기 LLVM 을 쓰므로 IR 에 한쪽만 읽는 표기를 쓰지 않는다 (`judge/ir-spelling`).
- 제조사의 약관은 확인하지 않았다. 공개 LLVM 에 이름이 있는 PlayStation 5 만 오브젝트까지 컴파일해 보았다.

## WebAssembly

지원할 예정이 없다. MIR 의 포인터는 언제나 8바이트라서 포인터가 4바이트인 보통의 WebAssembly 에는 맞지 않고, 64비트 메모리 형식 (memory64) 만 맞는다.
