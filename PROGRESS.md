# 진행 상황

| 단계 | 상태 | 증거 |
|---|---|---|
| 1. CPU 코어 | 통과 | [logs/stage1-riscv-tests.log](logs/stage1-riscv-tests.log), [logs/stage1-fpu.log](logs/stage1-fpu.log) |
| 2. MMU, 타이머, 인터럽트, UART | 진행 중 | |
| 3. 리눅스 부팅, 터미널 | 대기 | |
| 4. virtio 장치 | 대기 | |
| 5. 데스크톱 | 대기 | |
| 6. 측정과 최적화 | 대기 | |

## 1단계: CPU 코어 (2026-12-22)

- 결과: riscv-tests `d11abcf`의 `-p-` 테스트 **134/134 통과**. Node에서 `web/emulator.wasm`을 실행한 결과다.
- 소프트 FPU는 x86 하드웨어와 비교했다. 연산 15종 × 무작위 입력 150만 회, 정수 변환 200만 회에서 결과값과 예외 플래그가 모두 같다. 예외: `inf×0+qNaN`은 RISC-V와 x86의 명세가 달라 비교에서 뺐다. RMM 반올림은 x86에 없어서 이 비교로 검증되지 않는다.
- 테스트 실행기 검증: 코어의 `mulhsu`와 `sraw`에 일부러 버그를 넣자 해당 테스트 4개만 실패했다.
- 실행: `scripts/build-wasm.sh && scripts/build-riscv-tests.sh && node tests/riscv-tests.mjs --stage 1`
