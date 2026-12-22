# 진행 상황

| 단계 | 상태 | 증거 |
|---|---|---|
| 1. CPU 코어 | 통과 | [logs/stage1-riscv-tests.log](logs/stage1-riscv-tests.log), [logs/stage1-fpu.log](logs/stage1-fpu.log) |
| 2. MMU, 타이머, 인터럽트, UART | 통과 | [riscv-tests](logs/stage2-riscv-tests.log), [장치](logs/stage2-bare.log), [OpenSBI](logs/stage2-opensbi.log) |
| 3. 리눅스 부팅, 터미널 | 진행 중 | |
| 4. virtio 장치 | 대기 | |
| 5. 데스크톱 | 대기 | |
| 6. 측정과 최적화 | 대기 | |

## 1단계: CPU 코어 (2026-12-22)

- 결과: riscv-tests `d11abcf`의 `-p-` 테스트 **134/134 통과**. Node에서 `web/emulator.wasm`을 실행한 결과다.
- 소프트 FPU는 x86 하드웨어와 비교했다. 연산 15종 × 무작위 입력 150만 회, 정수 변환 200만 회에서 결과값과 예외 플래그가 모두 같다. 예외: `inf×0+qNaN`은 RISC-V와 x86의 명세가 달라 비교에서 뺐다. RMM 반올림은 x86에 없어서 이 비교로 검증되지 않는다.
- 테스트 실행기 검증: 코어의 `mulhsu`와 `sraw`에 일부러 버그를 넣자 해당 테스트 4개만 실패했다.
- 실행: `scripts/build-wasm.sh && scripts/build-riscv-tests.sh && node tests/riscv-tests.mjs --stage 1`

## 2단계: MMU, 타이머, 인터럽트, UART (2026-12-22)

- riscv-tests **246/246 통과**: 물리 주소 135개(미뤄 둔 `rv64si-p-dirty` 포함) + 가상 메모리 111개.
- 직접 쓴 베어메탈 장치 테스트 18개 통과. 같은 ELF가 QEMU `virt`에서도 18개 모두 통과하므로, 테스트 자체가 실제 규격과 맞는다.
- OpenSBI 1.7(우분투 패키지)이 부팅되어 UART, 타이머, 전원 장치, PMP 16개, Sstc를 인식한다. Buildroot로 빌드한 OpenSBI로는 3단계에서 다시 확인한다.
- 실행: `node tests/riscv-tests.mjs`, `scripts/build-bare.sh && node tests/bare.mjs`, `node tests/opensbi.mjs <fw_jump.bin>`
- 구현하지 않은 것: ASID(항상 0), 디버그 트리거, 하드웨어 성능 카운터(0으로 읽힘), RTC 알람.
