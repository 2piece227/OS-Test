// Thin wrapper around emulator.wasm for Node. It runs the exact file that the
// browser loads.
import { readFileSync } from 'node:fs';

const WASM = new URL('../web/emulator.wasm', import.meta.url);
const compiled = new WebAssembly.Module(readFileSync(WASM));

export const EXIT = { BUDGET: 0, IDLE: 1, POWEROFF: 2, REBOOT: 3 };
export const RAM_BASE = 0x80000000;

export class Machine {
  constructor({ ramMB = 256, virtualTime = true } = {}) {
    this.x = new WebAssembly.Instance(compiled, { env: { now_ms: () => performance.now() } }).exports;
    this.x.machine_new(ramMB, virtualTime ? 1 : 0);
    this.x.set_epoch_ms(virtualTime ? Date.UTC(2026, 0, 1) : Date.now());
  }
  /** Fresh view: the buffer is replaced whenever wasm memory grows. */
  ram() {
    return new Uint8Array(this.x.memory.buffer, this.x.ram_ptr(), this.x.ram_size());
  }
  load(addr, bytes) {
    this.ram().set(bytes, addr - RAM_BASE);
  }
  /** Loads the PT_LOAD segments; returns { entry, symbols }. */
  loadElf(bytes) {
    const b = Buffer.from(bytes);
    const u64 = (o) => Number(b.readBigUInt64LE(o));
    const phoff = u64(32), shoff = u64(40);
    for (let i = 0; i < b.readUInt16LE(56); i++) {
      const p = phoff + i * 56;
      if (b.readUInt32LE(p) !== 1) continue;
      const off = u64(p + 8), pa = u64(p + 24), size = u64(p + 32);
      if (size) this.load(pa, b.subarray(off, off + size));
    }
    const symbols = new Map();
    for (let i = 0; i < b.readUInt16LE(60); i++) {
      const s = shoff + i * 64;
      if (b.readUInt32LE(s + 4) !== 2) continue;
      const off = u64(s + 24), size = u64(s + 32);
      const str = u64(shoff + b.readUInt32LE(s + 40) * 64 + 24);
      for (let o = off; o < off + size; o += 24) {
        const n = str + b.readUInt32LE(o);
        symbols.set(b.toString('latin1', n, b.indexOf(0, n)), u64(o + 8));
      }
    }
    return { entry: u64(24), symbols };
  }
  /**
   * Standard boot layout: firmware at the start of RAM, kernel 2 MB above it,
   * initrd and device tree at the top.
   */
  boot({ firmware, kernel, initrd, args = '' }) {
    this.load(RAM_BASE, firmware);
    if (kernel) this.load(RAM_BASE + 0x200000, kernel);
    const top = RAM_BASE + this.x.ram_size();
    const dtb = top - 0x10000;
    let rd = 0;
    if (initrd) {
      rd = (dtb - initrd.length) & ~0xfff;
      rd >>>= 0;
      this.load(rd, initrd);
    }
    const a = Buffer.from(args);
    new Uint8Array(this.x.memory.buffer, this.x.scratch(a.length), a.length).set(a);
    return this.x.boot(BigInt(RAM_BASE), BigInt(dtb), a.length, BigInt(rd), BigInt(initrd?.length ?? 0));
  }
  uartOut() {
    const n = this.x.uart_out_len();
    if (!n) return '';
    const s = Buffer.from(new Uint8Array(this.x.memory.buffer, this.x.uart_out_ptr(), n)).toString('latin1');
    this.x.uart_out_clear();
    return s;
  }
  uartIn(text) {
    for (const b of Buffer.from(text)) this.x.uart_put(b);
  }
  reg(i) {
    return BigInt.asUintN(64, this.x.get_reg(i));
  }
}
