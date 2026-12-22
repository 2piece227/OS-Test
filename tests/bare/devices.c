// Bare-metal checks for the timers, interrupt controller and UART.
// Runs unchanged on emulator.wasm and on `qemu-system-riscv64 -M virt`.
typedef unsigned long u64;
typedef unsigned int u32;
typedef unsigned char u8;

#define R8(a) (*(volatile u8 *)(a))
#define R32(a) (*(volatile u32 *)(a))
#define R64(a) (*(volatile u64 *)(a))
#define CLINT 0x02000000UL
#define PLIC 0x0c000000UL
#define UART 0x10000000UL
#define UART_IRQ 10
#define csrr(r) ({ u64 v; asm volatile("csrr %0, " #r : "=r"(v)); v; })
#define csrw(r, v) asm volatile("csrw " #r ", %0" :: "r"((u64)(v)))
#define csrs(r, v) asm volatile("csrs " #r ", %0" :: "r"((u64)(v)))
#define csrc(r, v) asm volatile("csrc " #r ", %0" :: "r"((u64)(v)))

extern void m_vec(void), s_vec(void), enter_s(void);

static void putc(char c) {
  while (!(R8(UART + 5) & 0x20)) {}
  R8(UART) = c;
}
static void puts(const char *s) { while (*s) putc(*s++); }
static void putn(u64 v) {
  char b[20]; int i = 0;
  do b[i++] = '0' + v % 10; while (v /= 10);
  while (i) putc(b[--i]);
}
static int failed;
static void check(const char *name, int ok) {
  puts(ok ? "ok   " : "FAIL "); puts(name); putc('\n');
  if (!ok) failed++;
}

volatile u64 seen_cause, seen_count, seen_from_m, claimed, got, reclaim;
volatile u64 stval, sepc;

void handler(int from_m) {
  u64 cause = from_m ? csrr(mcause) : csrr(scause);
  seen_cause = cause;
  seen_from_m = from_m;
  seen_count++;
  if (cause >> 63) {
    switch (cause & 63) {
    case 3: R32(CLINT) = 0; break;
    case 7: R64(CLINT + 0x4000) = -1UL; break;
    case 1: csrc(sip, 2); break;
    case 5: csrw(0x14d, -1UL); break;
    case 9: {
      claimed = R32(PLIC + 0x201004);
      reclaim = R32(PLIC + 0x201004); // nothing else may be handed out
      if (claimed == UART_IRQ) {
        u8 iir = R8(UART + 2) & 15;
        if (iir == 4 || iir == 12) got = R8(UART);
      }
      R32(PLIC + 0x201004) = claimed;
      break;
    }
    }
  } else if (from_m) {
    csrw(mepc, csrr(mepc) + 4);
  } else {
    stval = csrr(stval);
    sepc = csrr(sepc);
    csrw(sepc, sepc + 4);
  }
}

static int wait_irq(u64 cause) {
  u64 end = csrr(time) + 80000000; // 8 seconds
  while (!seen_count && csrr(time) < end) {}
  return seen_count == 1 && seen_cause == (1UL << 63 | cause);
}

int main(void) {
  csrw(mtvec, m_vec);
  csrw(stvec, s_vec);
  csrw(0x3b0, -1UL);        // pmpaddr0: everything
  csrw(0x3a0, 0x1f);
  R8(UART + 1) = 0;
  R8(UART + 2) = 7;         // reset FIFOs
  puts("bare-metal device tests\n");

  // --- M mode timer and software interrupts
  u64 t0 = R64(CLINT + 0xbff8), t1;
  do t1 = R64(CLINT + 0xbff8); while (t1 == t0);
  check("mtime advances", t1 > t0);
  u64 ct = csrr(time);
  check("time CSR follows mtime", ct >= t1 && ct - t1 < 10000000);

  R64(CLINT + 0x4000) = -1UL;
  csrw(mie, 1 << 7);
  csrs(mstatus, 1 << 3);
  check("no early timer interrupt", seen_count == 0);
  u64 due = R64(CLINT + 0xbff8) + 20000;
  R64(CLINT + 0x4000) = due;
  int ok = wait_irq(7);
  check("machine timer interrupt", ok && R64(CLINT + 0xbff8) >= due);

  seen_count = 0;
  csrw(mie, 1 << 3);
  R32(CLINT) = 1;
  check("machine software interrupt", wait_irq(3));

  seen_count = 0;
  R64(CLINT + 0x4000) = R64(CLINT + 0xbff8) + 20000;
  csrw(mie, 1 << 7);
  asm volatile("wfi");
  check("wfi wakes on timer", wait_irq(7));
  csrc(mstatus, 1 << 3);
  csrw(mie, 0);

  // --- delegation to S mode
  csrw(mideleg, 0x222);
  csrw(medeleg, 0xb1ff);
  csrw(mcounteren, 7);
  csrs(0x30a, 1UL << 63);   // menvcfg.STCE
  csrw(0x14d, -1UL);
  seen_count = 0;
  enter_s();

  asm volatile("ecall");    // ecall from S is not delegated (bit 9)
  check("ecall from S goes to M", seen_count == 1 && seen_from_m && seen_cause == 9);
  seen_count = 0;
  asm volatile(".word 0xffffffff");
  check("illegal instruction delegated to S", seen_count == 1 && !seen_from_m && seen_cause == 2);
  seen_count = 0;
  asm volatile("ld x0, 0(%0)" :: "r"(0x0a000000UL));
  check("load access fault, stval", seen_count == 1 && seen_cause == 5 && stval == 0x0a000000UL);

  seen_count = 0;
  csrw(sie, 0x222);
  csrs(sstatus, 2);
  csrs(sip, 2);
  check("supervisor software interrupt", wait_irq(1) && !seen_from_m);

  seen_count = 0;
  due = csrr(time) + 20000;
  csrw(0x14d, due);
  ok = wait_irq(5);
  check("stimecmp (Sstc) interrupt", ok && !seen_from_m && csrr(time) >= due);

  // --- PLIC and UART
  seen_count = 0;
  R32(PLIC + 4 * UART_IRQ) = 1;
  R32(PLIC + 0x2080) = 1 << UART_IRQ;
  R32(PLIC + 0x201000) = 1; // threshold masks priority 1
  R8(UART + 1) = 2;         // transmitter empty interrupt
  for (volatile int i = 0; i < 100000; i++) {}
  check("PLIC threshold masks", seen_count == 0);
  R32(PLIC + 0x201000) = 0;
  ok = wait_irq(9);
  for (volatile int i = 0; i < 100000; i++) {}
  int quiet = seen_count == 1; // printing would raise the interrupt again
  R8(UART + 1) = 0;
  check("UART transmit interrupt via PLIC", ok && claimed == UART_IRQ);
  check("claimed source is not handed out twice", reclaim == 0);
  check("reading IIR clears the interrupt", quiet);

  seen_count = 0;
  got = 0;
  R8(UART + 1) = 1;
  puts("send x\n");
  ok = wait_irq(9);
  check("UART receive interrupt", ok && claimed == UART_IRQ && got == 'x');
  check("receiver empty again", !(R8(UART + 5) & 1));
  R8(UART + 1) = 0;

  puts(failed ? "FAILED " : "ALL PASSED ");
  putn(failed);
  putc('\n');
  R32(0x100000) = 0x5555;   // power off
  for (;;) {}
}
