# 연결 확인

`vrc.json` 의 `link` 에 적은 것이 프로그램에 연결되는지 확인한다. AppKit, Metal, C 파일, C++ 파일의 함수를 하나씩 부르고 결과를 한 줄씩 출력한다.

```
vrc run --manifest probes/link/vrc.json
```

`node judge/vrc/run.ts link` 가 두 최적화 수준에서 돌리고 출력을 확인한다.
