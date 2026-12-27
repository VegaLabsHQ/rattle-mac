# 가져온 파일의 출처

파일째 가져온 것은 아래 13개다. 첫 커밋에는 받은 바이트 그대로 있고, 고친 내용은 그다음 커밋부터 있다. `node chain/origins.ts --check` 가 이 표를 첫 커밋과 비교한다.

- 원본과의 차이: `git diff $(git rev-list --max-parents=0 HEAD) HEAD -- <파일>`. 옮긴 파일은 `-M` 을 더한다.
- 판정: "그대로" 는 고치지 않고 쓴다. "고쳐서" 는 구조를 유지하고 우리 규칙에 맞게 고친다. "초안" 은 참고해서 새로 쓰거나 크게 바꾼다.
- 외부 파일을 새로 가져오기 전에 라이선스와 내용을 먼저 검토한다. 표는 첫 커밋의 파일만 적는다.
- `patches/antt-macos.patch` 는 출처 커밋의 `antt/` 부분을 `git diff` 형식으로 받은 것이다. blob id 는 이 패치 파일의 것이다. 나머지 파일의 blob id 는 출처 저장소의 것과 같다.

| 첫 커밋의 파일 | 출처 저장소 | 출처 커밋 | 출처 경로 | blob id | 라이선스 | 판정 |
|---|---|---|---|---|---|---|
| `translate/Cargo.toml` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/Cargo.toml` | `413e3014aeb64a7728654f5d30ebb08fd4a8357d` | Apache-2.0 | 고쳐서 |
| `translate/Cargo.lock` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/Cargo.lock` | `d75b18b5b5ba71eae5b4b7b8f449ce936a9dd60e` | Apache-2.0 | 고쳐서 |
| `translate/src/arith.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/arith.rs` | `7323dd0f95aef7b4d842ae23fe48fd5d0b80bd5f` | Apache-2.0 | 고쳐서 |
| `translate/src/body.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/body.rs` | `c26e8c16a1f3d885266cfb4dc7db5eff72d099b0` | Apache-2.0 | 고쳐서 |
| `translate/src/emit.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/emit.rs` | `de21b22bd98e567f954a0d89ee3aafb78f1d7e6a` | Apache-2.0 | 고쳐서 |
| `translate/src/file.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/file.rs` | `209741cf184f3656f3c94f5ea6a44726084b0c69` | Apache-2.0 | 고쳐서 |
| `translate/src/main.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/main.rs` | `70ddd189e790d729892727df2cc15723cd3fe47e` | Apache-2.0 | 고쳐서 |
| `translate/src/mir.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/mir.rs` | `179d0a2aca62f3d794dc6427dee14f3f0ba26002` | Apache-2.0 | 고쳐서 |
| `translate/src/types.rs` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/types.rs` | `4eefc7b9716c087d54afae3efa292ba8c44d60fe` | Apache-2.0 | 고쳐서 |
| `translate/src/runtime.c` | `roscopeco/rattle` | `5a4ea32c0131410eeeecd852e735c43165920990` | `port-macos/rattle-arm64/src/runtime.c` | `2f9e9f6a5d35663a2bf38b863a50b09c1a248c9d` | Apache-2.0 | 초안 |
| `patches/antt-macos.patch` | `roscopeco/rattle` | `8af878a349fcc4f89e7fa046f391fb9012d25238` | `antt/` | `f43165d4a444d25198013f9713b77033a1db26d3` | Apache-2.0 | 그대로 |
| `judge/suite/check_programs.py` | `openrattleorg/rattle` | `7527ef25f3069820cd50935c19c8e32686b2ed33` | `rattle/bootstrap/macos/check_programs.py` | `fcbd79dc0f6ddc1fe5da29262a49a30923a08ecc` | Apache-2.0 | 고쳐서 |
| `judge/suite/exceptions.json` | `openrattleorg/rattle` | `7527ef25f3069820cd50935c19c8e32686b2ed33` | `rattle/bootstrap/macos/exceptions.json` | `5411b25b646384322fad27d089a454d4999a5698` | Apache-2.0 | 초안 |

첫 커밋 뒤에 옮긴 파일: `translate/src/runtime.c` 는 `runtime/calls.c` 로 옮긴 뒤 `runtime/` 의 `start.c`, `threads.c`, `pages.c`, `calls.c` 로 나눴고, `translate/Cargo.lock` 은 지웠다 (루트의 `Cargo.lock` 이 대신한다). `translate/src/body/vectors.rs` 는 `translate/src/body.rs` 에서 나눈 것이고, `translate/src` 의 다른 파일에도 원본에서 옮긴 작은 부분이 있다.

## 공식 소스의 일부가 들어 있는 파일

아래 파일은 우리가 썼지만 공식 저장소 (`anthropics/rattle`, 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`, Apache-2.0, Copyright 2026 Anthropic PBC) 의 코드를 옮기거나 고친 부분이 있다. 아래에 따로 적은 것이 아니면 파일의 첫 줄에 원본의 저작권 표시와 고쳤다는 표시가 있다.

- `judge/enter/library/lib.rt`: 공식 `rattle/tests/ffi/library/src/lib.rt`
- `judge/suite/twins/tree.rt`: 공식 `rattle/tests/library/paths/tree.rt`
- `judge/suite/twins/offsets.rt`: 공식 `rattle/tests/buffer_lists/offsets/src/main.rt`
- `judge/suite/twins/callbacks_callers.c`: 공식 `rattle/tests/ffi/callbacks/callers.c`
- `judge/suite/twins/ended_stacks.rt`: 공식 `rattle/library/std/tests/threads/left_stacks/src/main.rt`
- `judge/suite/twins/large_statics.rt`: 공식 `rattle/tests/arrays/large/src/main.rt`
- `judge/ops/rows/src/code.rt`: 공식 `rattle/compiler/backend/codegen/quick/tests/vectors/src/writer.rt`
- `judge/ops/rows/src/table.rt`: 공식 `rattle/compiler/backend/codegen/optimizing/tests/vectors/src/pools.rt`
- `judge/mir/interpret/src/main.rt`: 공식 `rattle/compiler/backend/codegen/baseline/tests/fuzz/src/main.rt`
- `judge/source/interpret/src/main.rt`: 공식 `rattle/compiler/cli/rattle/src/interpret.rt`
- `vrc/parts/heap/lib.rt`: 공식 `rattle/library/heap/src/lib.rt`
- `vrc/parts/heap/alloc.rt`: 공식 `rattle/library/heap/src/alloc.rt`
- `judge/suite/twins/stacks.rt`: 공식 `rattle/tests/config/recursion.rt`
- `antt-link/Cargo.toml`, `antt-link/facade/Cargo.toml`: 공식 `rattle/bootstrap/image/Cargo.toml`
- `antt-link/src/lib.rs`: 공식 `rattle/bootstrap/image/main.rs`
- `judge/suite/twins/system_calls.rt`: 공식 `rattle/tests/programs/linux/unclaimed/src/main.rt` 와 `rattle/tests/programs/linux/others/src/main.rt` (원본에 저작권 표시가 없다)
- `judge/suite/twins/tree.stdout`: 공식 `rattle/tests/library/paths/tree.output` 에서 파일 이름 하나를 바꿨다. `extensions.stdout`: 공식 `rattle/tests/library/io/extensions.stdout` 에서 `/dev/null` 의 장치 번호를 259 에서 macOS 의 770 으로 바꿨다. 둘은 기대 출력이라 표시를 넣지 않았다
- `judge/ops/rows/src/operands.rt` 의 `Random`: 공식 `rattle/compiler/backend/codegen/baseline/tests/programs/src/random.rt`. 그 파일은 Rand 프로젝트의 코드를 고친 것이고 (Apache-2.0 또는 MIT), 원본의 표시가 `Random` 위에 있다
- `translate/src/file.rs` 의 체크섬: 공식 `rattle/compiler/encoding/src/checksum.rt` 의 알고리즘과 상수다. 파일 형식을 읽는 데 필요하다. `translate/tests/support/bodies.rs` 도 같은 상수를 쓴다
- `translate/tests/reference/sha256.rs`: 공식 `rattle/logic/semantics/denotation/src/Sha256.antt` 의 정의 (FIPS 180-4) 를 따라 썼다
- `judge/mir/official.patch`, `judge/vectors/units.patch`, `judge/proof/antt-tests.patch`: 공식 소스의 사본에 적용하는 패치라서 원본의 줄이 들어 있다

## 공식 소스의 패치

공식 소스는 고치지 않는다 (`RULES.md` 의 규칙 4). `chain/patched.ts` 가 사본에 아래 패치를 번호 순서로 적용하고, 프로그램은 모두 그 컴파일러로 만든다. 바꾼 공식 파일마다 이유를 한 줄씩 적는다. `node chain/origins.ts --check` 가 이 목록을 패치와 비교한다. 패치를 고치는 방법은 `chain/README.md` 에 있다.

### `0001-target-cfg.patch`

옵션 `--cfg-target aarch64-macos` 를 더한다. 공식 컴파일러는 `cfg(target_os)` 를 `linux`, `target_arch` 를 `x86_64` 로 고정하므로, 이 옵션이 없으면 rustc 와 Rattle 이 한 소스에서 서로 다른 코드를 읽는다. 받는 값은 이것과 기본값 `x86_64-linux` 둘뿐이다.

- `rattle/compiler/syntax/expand/src/conditions.rt`: crate 의 설정에 대상 시스템을 더하고, `target_arch`, `target_os`, `target_vendor` 의 값을 거기서 고른다.
- `rattle/compiler/syntax/expand/src/lib.rt`: 대상 시스템의 타입을 공개한다.
- `rattle/compiler/driver/src/lib.rt`: 명령줄의 crate 들이 그 타입을 `driver` 에서 가져오게 한다.
- `rattle/compiler/driver/src/modules.rt`: 소스를 읽기 전에 대상을 정하는 함수를 더한다.
- `rattle/compiler/cli/src/arguments.rt`: 옵션을 읽고, 모르는 값은 오류로 거부한다.
- `rattle/compiler/cli/src/steps.rt`: crate 하나를 읽는 모든 단계에 값을 넘긴다.
- `rattle/compiler/cli/rattle/src/build/crates.rt`: 여러 crate 를 한 번에 만드는 `build` 단계가 crate 마다 값을 둔다.
- `rattle/compiler/cli/rattle/src/build/jobs.rt`: `build` 단계가 crate 를 읽을 때 값을 넘긴다.
- `rattle/compiler/cli/rattle/src/inputs.rt`: 증명이 어느 대상으로 만들어졌는지 기록한다. 대상이 다른 증명을 섞으면 거부한다.

이 옵션은 `.rs` 파일의 `cfg` 만 바꾼다. 맥의 rustc 1.99.0 과 다른 것이 넷 남는다. 앞의 셋은 `chain/test/patched.test.ts` 가 `rustc --print cfg` 와 비교한다.

- `target_has_atomic = "128"` 은 rustc 에서만 참이다. MIR 에는 16바이트 원자적 연산이 없다 (공식 `logic/semantics/language/src/Target.antt:52`).
- `target_feature = ".."` (`neon`, `lse` 등) 은 rustc 에서만 참이다.
- `target_has_atomic_primitive_alignment = ".."` 는 rustc 에서만 참이다. 공식 컴파일러가 모르는 이름이고 Linux 에서도 같다.
- `std::env::consts` 의 `OS`, `ARCH`, `DLL_EXTENSION`, `DLL_SUFFIX` 는 `cfg` 가 아니라 표준 라이브러리의 상수라서 대상과 상관없이 `linux`, `x86_64`, `so`, `.so` 다. 두 컴파일러로 빌드하는 코드는 이 상수 대신 `cfg` 를 쓴다.

`#![targets(..)]` 줄에는 계속 `x86_64-linux` 를 적는다. 공식 컴파일러가 모르는 이름을 거부하기 때문이다.

### `0002-mir-of-conditional-verdict.patch`

`verdict` 단계가 `--image` 없이 `--mir --axiom PATH` 를 받게 한다. 공식 컴파일러는 C 함수를 부르지 않는 프로그램만 검증한 MIR 을 쓰는데, 맥 프로그램은 모두 C 함수를 부른다. 거부하는 규칙은 그대로다. `--image` 가 있을 때 거부하는 프로그램은 여기서도 같은 문구로 거부한다.

- `rattle/compiler/cli/src/arguments.rt`: `--mir` 와 함께 온 `--axiom PATH` 를 받는다. 그때 쓰이지 않는 `--processor` 는 거부한다.
- `rattle/compiler/cli/rattle/src/main.rt`: `--axiom PATH` 가 있으면 C 함수가 있는 프로그램의 판정으로 보낸다.
- `rattle/compiler/cli/rattle/src/proofs.rt`: `--mir` 가 있으면 실행 파일 대신 MIR 을 쓴다.
- `rattle/compiler/cli/rattle/src/hosted.rt`: MIR 을 쓰는 함수를 더하고, 공리 목록을 쓰는 코드를 실행 파일과 함께 쓴다.
- `rattle/compiler/cli/rattle/src/sources.rt`: C 함수를 부르지 않는 프로그램의 오류가 `--axiom` 도 말하게 한다.
- `rattle/compiler/proving/prover/src/verdict/assuming.rt`: 가져온 함수마다 C 와의 경계 기록 (심볼, 헤더, 슬라이스인 매개변수) 을 MIR 에 넣는다. 정리에는 이 기록이 없으므로, 넣지 않으면 번역기가 어느 C 함수를 어떻게 부를지 알 수 없다.

검증한 MIR 의 마지막 crate 에는 가져온 함수와 그 경계 기록이 함께 있다. 기록의 형식은 보통 MIR 의 것과 바이트까지 같다. 앞의 crate 에 같은 모양의 상수가 있으면 소스가 쓴 것이다. 그래서 `vrc prove` 는 기록이 있는 함수가 공리 목록의 함수와 정확히 같지 않으면 거부한다.

### `0003-references-beside-bodies.patch`

`bodies` 단계가 `--references-output FILE` 을 받게 한다. MIR 은 모든 포인터의 타입이 같아서 다른 번역기는 `&mut T` 를 일반 포인터와 구별할 수 없고, 어떤 포인터 둘이든 겹칠 수 있다고 보아야 한다. 이 파일은 함수마다 어느 매개변수가 소스에서 `&mut T`, `&T`, `&mut [T]`, `&[T]` 인지와 `T` 가 무엇인지, 그리고 crate 에 `unsafe` 가 있는지를 적는다. MIR 과 `.bodies` 파일은 바이트까지 그대로다. 파일의 형식은 `translate/src/file/references.rs` 에 있고, 쓰는 방법은 `translate/README.md` 의 "참조의 보장" 에 있다.

- `rattle/compiler/lower/src/references.rt`: 새 파일. 함수의 매개변수 타입에서 참조를 찾고, 가리키는 타입을 MIR 의 타입으로 바꾼다. MIR 로 바꾸면 참조였다는 것이 없어지므로 바꾸는 단계에서 해야 한다.
- `rattle/compiler/lower/src/lib.rt`: 새 모듈을 더하고 두 타입을 공개한다.
- `rattle/compiler/lower/src/context.rt`: 함수를 MIR 로 바꾼 결과에 이 목록을 함께 담는다.
- `rattle/compiler/driver/src/passes/lowering.rt`: 바꾼 함수마다 목록에 더한다.
- `rattle/compiler/driver/src/passes.rt`: 그 함수를 다른 모듈에서 쓰게 한다.
- `rattle/compiler/driver/src/passes/demands.rt`: MIR 로 바꾼 바로 뒤에 부른다. 함수 본문의 매크로가 펼친 코드에 `unsafe` 가 있는지도 적는다. 본문을 펼치는 경로가 둘 (검사하기 전과 검사에 실패한 뒤) 이라서, 둘이 만나는 곳에서 적는다.
- `rattle/compiler/driver/src/checked.rt`: 검사한 항목의 결과에 목록과 `unsafe` 여부를 담는다.
- `rattle/compiler/driver/src/macros.rt`: 펼친 코드나 모듈에 `unsafe` 라는 단어가 있는지 본다.
- `rattle/compiler/driver/src/inspect.rt`: `Expansion` 에 더한 필드를 채운다.
- `rattle/compiler/driver/src/bodies.rt`: crate 전체의 목록을 모으고, 모듈과 매크로가 펼친 코드에서 `unsafe` 를 찾는다.
- `rattle/compiler/driver/src/lib.rt`: 모은 타입을 공개한다.
- `rattle/compiler/resolve/src/macros.rt`: 펼친 코드가 기본 할당기인지 적는다. 컴파일러가 `main` 이 있는 crate 마다 `std` 의 `default_allocator!` 를 더하는데, 그 안의 `unsafe` 는 crate 의 것이 아니다. 세면 모든 프로그램이 `unsafe` 가 있는 crate 가 된다.
- `rattle/compiler/cli/src/arguments.rt`: 옵션 `--references-output` 을 받는다. `bodies` 에서만 쓰고, 다른 입력이나 출력과 같은 파일은 거부한다.
- `rattle/compiler/cli/src/header.rt`: 파일의 종류 `references` 를 더하고, 첫 줄을 만드는 함수를 공개한다.
- `rattle/compiler/cli/src/references.rt`: 새 파일. 목록을 파일로 쓴다. 다른 `.bodies` 의 것으로 잘못 읽지 않도록 그 체크섬을 함께 적는다.
- `rattle/compiler/cli/src/lib.rt`: 새 모듈을 더한다.
- `rattle/compiler/cli/rattle/src/bodies.rt`: 옵션이 있으면 `.bodies` 와 함께 쓴다.

`unsafe` 는 단어로 센다. `unsafe` 가 필요한 블록, 함수, `impl`, 속성, 외부 함수 선언에는 모두 이 단어가 있다. `cfg` 로 빠진 코드는 세지 않고, 매크로가 펼친 코드는 센다. 그래서 `thread_local!` 이나 `#[global_allocator]` 를 쓰는 crate 는 `unsafe` 가 있는 crate 다.

패치한 일곱 crate (`expansion`, `resolve`, `lower`, `driver`, `cli`, `prover`, `rattle`) 자신의 공식 증명은 다시 돌리지 않았다. 패치가 더한 함수가 공식 `specs/Allows.antt` 에 없으므로 그대로는 통과하지 않을 수 있다. 우리는 이 증명을 쓰지 않는다.
