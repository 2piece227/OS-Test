// Bare-metal workloads for measuring emulation speed. Prints one line per
// workload: name, instructions, mtime ticks, checksum.
typedef unsigned long u64;
typedef unsigned int u32;
typedef unsigned char u8;
#define csrr(r) ({ u64 v; asm volatile("csrr %0, " #r : "=r"(v)); v; })
static void putc(char c) { *(volatile u8 *)0x10000000UL = c; }
static void puts(const char *s) { while (*s) putc(*s++); }
static void putn(u64 v) { char b[20]; int i = 0; do b[i++] = '0' + v % 10; while (v /= 10); while (i) putc(b[--i]); }
void handler(int m) { puts("trap\n"); for (;;) {} }
extern void m_vec(void);

static u32 pix[256 * 1024];
static u8 text[65536];

static u64 integer(void) { u64 a = 1, b = 7; for (int i = 0; i < 12000000; i++) { a = a * 31 + (b ^ (a >> 7)); b += a & 0xff; if (a & 4) b ^= 0x55; } return a ^ b; }
static u64 memory(void) { u64 s = 0; for (int r = 0; r < 24; r++) for (int i = 0; i < 256 * 1024; i++) { u32 p = pix[i]; pix[i] = ((p >> 1) & 0x7f7f7f7f) + (i * 0x01010101u >> 1); s += p; } return s; }
static u32 hash(const u8 *p, int n) { u32 h = 5381; while (n--) h = h * 33 ^ *p++; return h; }
static u64 calls(void) { u64 s = 0; for (int r = 0; r < 400000; r++) s += hash(text + (r * 61 & 0xfff0), 12 + (r & 15)); return s; }
static u64 floats(void) { double x = 0.5, y = 1.25, z = 0; for (int i = 0; i < 4000000; i++) { z = z * 0.999 + x * y; x = x + 0.0001; y = 2.0 - x / 3.0; if (x > 1.5) x = 0.5; } union { double d; u64 u; } u = {z}; return u.u; }
static int cmp(u32 a, u32 b) { return a < b; }
static u64 sort(void) { int (*volatile f)(u32, u32) = cmp; int (*g)(u32, u32) = f; u64 s = 0; for (int r = 0; r < 12; r++) { u32 x = r + 1; for (int i = 0; i < 8192; i++) { x = x * 1664525 + 1013904223; pix[i] = x; } for (int gap = 4096; gap; gap /= 2) for (int i = gap; i < 8192; i++) { u32 v = pix[i]; int j = i; while (j >= gap && g(v, pix[j - gap])) { pix[j] = pix[j - gap]; j -= gap; } pix[j] = v; } s = s * 31 + pix[100 * r]; } return s; }

int main(void) {
  asm volatile("csrw mtvec, %0; csrs mstatus, %1" :: "r"(m_vec), "r"(3UL << 13));
  struct { const char *n; u64 (*f)(void); } t[] = {{"integer", integer}, {"memory", memory}, {"calls", calls}, {"floats", floats}, {"sort", sort}};
  for (int i = 0; i < 65536; i++) text[i] = i * 7 >> 2;
  for (int i = 0; i < 5; i++) {
    u64 t0 = csrr(time), i0 = csrr(instret);
    u64 r = t[i].f();
    u64 i1 = csrr(instret), t1 = csrr(time);
    puts(t[i].n); putc(' '); putn(i1 - i0); putc(' '); putn(t1 - t0); putc(' '); putn(r); putc('\n');
  }
  *(volatile u32 *)0x100000 = 0x5555;
  for (;;) {}
}
