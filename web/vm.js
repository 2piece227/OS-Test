// The virtual machine as plain JavaScript: loads emulator.wasm and the guest
// images, and moves bytes in and out. Shared by the browser worker and Node,
// so it uses no browser-only or Node-only API.

export const EXIT = { BUDGET: 0, IDLE: 1, POWEROFF: 2, REBOOT: 3 };
export const RAM_BASE = 0x80000000;
export const DEFAULT_ARGS = 'console=ttyS0';

export async function gunzip(bytes) {
  const s = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Uint8Array(await new Response(s).arrayBuffer());
}

export class VM {
  constructor(module, { ramMB = 256, virtualTime = false } = {}) {
    let mem;
    const env = {
      now_ms: () => performance.now(),
      random: (ptr, len) => {
        const b = new Uint8Array(len);
        for (let i = 0; i < len; i += 65536) crypto.getRandomValues(b.subarray(i, i + 65536));
        new Uint8Array(mem.buffer, ptr, len).set(b);
      },
    };
    this.x = new WebAssembly.Instance(module, { env }).exports;
    mem = this.x.memory;
    this.x.machine_new(ramMB, virtualTime ? 1 : 0);
    this.x.set_epoch_ms(virtualTime ? Date.UTC(2026, 0, 1) : Date.now());
    this.decoder = new TextDecoder();
    this.fetchChunk = null;
    this.onError = (e) => { throw e; };
    this.chunksLoaded = 0;
  }

  // Views are created on demand: growing wasm memory detaches old ones.
  bytes(ptr, len) {
    return new Uint8Array(this.x.memory.buffer, ptr, len);
  }
  ram() {
    return this.bytes(this.x.ram_ptr(), this.x.ram_size());
  }
  load(addr, data) {
    this.ram().set(data, addr - RAM_BASE);
  }
  scratch(data) {
    this.bytes(this.x.scratch(data.length), data.length).set(data);
    return data.length;
  }

  /**
   * Boot layout: firmware at the start of RAM, kernel 2 MB above it, initrd
   * and device tree at the top.
   */
  boot({ firmware, kernel, initrd, args = DEFAULT_ARGS }) {
    this.load(RAM_BASE, firmware);
    if (kernel) this.load(RAM_BASE + 0x200000, kernel);
    const dtb = RAM_BASE + this.x.ram_size() - 0x10000;
    let rd = 0;
    if (initrd) {
      rd = Math.floor((dtb - initrd.length) / 4096) * 4096;
      this.load(rd, initrd);
    }
    const n = this.scratch(new TextEncoder().encode(args));
    return this.x.boot(BigInt(RAM_BASE), BigInt(dtb), n, BigInt(rd), BigInt(initrd?.length ?? 0));
  }

  /** `fetchChunk(i)` resolves to the bytes of chunk i; chunks in `empty` hold only zeros. */
  attachDisk(size, chunk, empty, fetchChunk) {
    this.x.disk_new(size, chunk);
    this.fetchChunk = fetchChunk;
    this.empty = new Set(empty);
    this.inFlight = new Map();
    /** Chunks in the order in which the guest asked for them. */
    this.chunkOrder = [];
  }
  putChunk(i, data) {
    if (this.x.disk_has(i)) return;
    this.x.disk_put(i, this.scratch(data));
    this.chunksLoaded++;
  }
  /** Fetches chunk i unless it is there or on its way. */
  loadChunk(i) {
    if (this.x.disk_has(i)) return Promise.resolve();
    let p = this.inFlight.get(i);
    if (!p) {
      p = this.fetchChunk(i).then((d) => this.putChunk(i, d)).finally(() => this.inFlight.delete(i));
      this.inFlight.set(i, p);
    }
    return p;
  }
  /** Starts fetching whatever the guest is waiting for. */
  pumpDisk(onArrival) {
    if (!this.fetchChunk) return;
    for (let i; (i = this.x.disk_wanted()) >= 0;) {
      if (this.empty.has(i)) {
        this.x.disk_put(i, 0);
        continue;
      }
      this.chunkOrder.push(i);
      this.loadChunk(i).then(() => onArrival?.(), this.onError);
    }
  }

  uartOutBytes() {
    const n = this.x.uart_out_len();
    if (!n) return null;
    const b = this.bytes(this.x.uart_out_ptr(), n).slice();
    this.x.uart_out_clear();
    return b;
  }
  uartOut() {
    const b = this.uartOutBytes();
    return b ? this.decoder.decode(b, { stream: true }) : '';
  }
  uartIn(text) {
    for (const b of new TextEncoder().encode(text)) this.x.uart_put(b);
  }

  reg(i) {
    return BigInt.asUintN(64, this.x.get_reg(i));
  }
  instructions() {
    return Number(this.reg(33));
  }
}

/**
 * Loads everything a profile of images/manifest.json needs.
 * `get(path)` resolves to the bytes of a file under images/.
 */
export async function loadProfile(manifest, name, get, onProgress = () => {}) {
  const p = manifest.profiles[name];
  if (!p) throw new Error(`unknown profile "${name}"`);
  const load = async (f) => {
    const raw = await get(f);
    onProgress(f, raw.length);
    return f.endsWith('.gz') ? gunzip(raw) : raw;
  };
  const [firmware, kernel, initrd] = await Promise.all([
    load(manifest.firmware),
    load(manifest.kernel),
    p.initrd ? get(p.initrd) : undefined, // the kernel unpacks it itself
  ]);
  return { firmware, kernel, initrd, args: p.args, ramMB: p.ramMB, disk: p.disk };
}
