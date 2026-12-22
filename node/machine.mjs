// Node side of web/vm.js: file access and ELF loading for tests.
import { readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { VM, EXIT, RAM_BASE, loadProfile } from '../web/vm.js';

export { EXIT, RAM_BASE };
const web = new URL('../web/', import.meta.url);
const compiled = new WebAssembly.Module(readFileSync(new URL('emulator.wasm', web)));

export class Machine extends VM {
  constructor({ ramMB = 256, virtualTime = true } = {}) {
    super(compiled, { ramMB, virtualTime });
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
}

const image = async (f) => new Uint8Array(await readFile(new URL('images/' + f, web)));

/** Creates a machine ready to run one of the profiles in images/manifest.json. */
export async function bootProfile(name, { virtualTime = false, extraArgs = '' } = {}) {
  const manifest = JSON.parse(Buffer.from(await image('manifest.json')).toString());
  const p = await loadProfile(manifest, name, image);
  const m = new Machine({ ramMB: p.ramMB, virtualTime });
  if (p.disk) {
    const { gunzip } = await import('../web/vm.js');
    m.attachDisk(p.disk.size, p.disk.chunk, async (i) => {
      if (p.disk.empty?.includes(i)) return new Uint8Array(0);
      return gunzip(await image(`${p.disk.dir}/${i}.gz`));
    });
  }
  m.boot({ ...p, args: `${p.args} ${extraArgs}`.trim() });
  return m;
}

const tick = () => new Promise((r) => setImmediate(r));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Drives a machine like a person at a serial terminal: `until` waits for text,
 * `send` types, `cmd` runs a shell command and returns its output.
 */
export class Console {
  constructor(machine, { echo = true } = {}) {
    this.m = machine;
    this.echo = echo;
    this.log = '';
    this.at = 0; // everything before this has been consumed by `until`
    this.exit = EXIT.BUDGET;
    this.start = performance.now();
  }
  async step() {
    const m = this.m;
    this.exit = m.x.run(2_000_000);
    const s = m.uartOut();
    if (s) {
      this.log += s;
      if (this.echo) process.stdout.write(s);
    }
    m.pumpDisk();
    if (this.exit === EXIT.IDLE) {
      const ms = Math.min(m.x.idle_ms(), 20);
      m.x.idle_skip(); // no effect in real time
      if (ms > 0.5) await sleep(ms); else await tick();
    } else {
      await tick();
    }
  }
  async until(pattern, timeoutMs = 60000) {
    const end = performance.now() + timeoutMs;
    for (;;) {
      const rest = this.log.slice(this.at);
      const hit = typeof pattern === 'string'
        ? (rest.includes(pattern) ? { index: rest.indexOf(pattern), 0: pattern } : null)
        : pattern.exec(rest);
      if (hit) {
        this.at += hit.index + hit[0].length;
        return rest.slice(0, hit.index);
      }
      if (this.exit >= EXIT.POWEROFF) throw new Error(`machine stopped while waiting for ${pattern}`);
      if (performance.now() > end) {
        throw new Error(`timeout waiting for ${pattern}; pc=0x${this.m.reg(32).toString(16)}\nlast output: ${this.log.slice(-800)}`);
      }
      await this.step();
    }
  }
  send(text) {
    this.m.uartIn(text);
  }
  /** Returns [exit status, output]. */
  async cmd(line, timeoutMs) {
    this.n = (this.n ?? 0) + 1;
    const tag = `@${this.n}@`;
    // The shell echoes and may wrap this line. Neither marker can match the
    // echo: the first needs a line of its own, the second an expanded "$?".
    this.send(`echo "${tag}<"; ${line}; echo "${tag}$?${tag}"\n`);
    await this.until(new RegExp(`\n${tag}<\r?\n`), timeoutMs);
    const out = await this.until(new RegExp(`${tag}(\\d+)${tag}`), timeoutMs);
    const end = this.at;
    await this.until(/[#$] $/, timeoutMs); // the next prompt
    const status = Number(new RegExp(`${tag}(\\d+)${tag}$`).exec(this.log.slice(0, end))[1]);
    return [status, out.replaceAll('\r', '')];
  }
  seconds() {
    return (performance.now() - this.start) / 1000;
  }
}
