// Runs the machine off the main thread. Works in short bursts and yields in
// between, so messages (keys, mouse, disk data) are handled without
// SharedArrayBuffer.
import { VM, EXIT, loadProfile, gunzip } from './vm.js';

const BURST_MS = 8;
let vm = null, ctx = null, running = false, timer = 0, stopped = false;
let cursorSerial = -1;
let stat = { t: 0, insns: 0, busy: 0 };
const post = (t, data = {}, transfer = []) => self.postMessage({ t, ...data }, transfer);

const chan = new MessageChannel();
chan.port1.onmessage = () => burst();
/** Continue as soon as pending messages have been handled. */
function soon() {
  if (running || stopped) return;
  running = true;
  clearTimeout(timer);
  chan.port2.postMessage(0);
}

function burst() {
  running = false;
  if (!vm || stopped) return;
  const t0 = performance.now();
  let code;
  do code = vm.x.run(200_000); while (code === EXIT.BUDGET && performance.now() - t0 < BURST_MS);
  output();
  vm.pumpDisk(soon);
  const t1 = performance.now();
  stat.busy += t1 - t0;
  if (t1 - stat.t > 1000) report(t1);
  if (code >= EXIT.POWEROFF) {
    stopped = true;
    report(performance.now());
    post('exit', { reboot: code === EXIT.REBOOT });
  } else if (code === EXIT.IDLE) {
    // The upper bound keeps the statistics fresh.
    timer = setTimeout(soon, Math.min(vm.x.idle_ms(), 500));
  } else soon();
}

function report(now) {
  const n = vm.instructions();
  const dt = now - stat.t;
  post('stats', {
    mips: (n - stat.insns) / dt / 1000,
    load: Math.min(1, stat.busy / dt),
    insns: n,
    chunks: vm.chunksLoaded,
  });
  stat = { t: now, insns: n, busy: 0 };
}

function output() {
  const out = vm.uartOutBytes();
  if (out) post('uart', { data: out }, [out.buffer]);
  const x = vm.x;
  const w = x.gpu_info(0), h = x.gpu_info(1), dw = x.gpu_info(4);
  if (dw && ctx) {
    const c = ctx.canvas;
    if (c.width !== w || c.height !== h) {
      c.width = w;
      c.height = h;
      post('mode', { w, h });
    }
    const px = new Uint8ClampedArray(x.memory.buffer, x.gpu_screen(), w * h * 4);
    ctx.putImageData(new ImageData(px, w, h), 0, 0, x.gpu_info(2), x.gpu_info(3), dw, x.gpu_info(5));
    x.gpu_clear_dirty();
  }
  const serial = x.gpu_info(7);
  if (serial !== cursorSerial) {
    cursorSerial = serial;
    const px = new Uint8ClampedArray(x.memory.buffer, x.gpu_cursor(), 64 * 64 * 4).slice();
    post('cursor', { visible: !!x.gpu_info(8), hot: [x.gpu_info(9), x.gpu_info(10)], px }, [px.buffer]);
  }
}

async function start({ profile, canvas, args }) {
  ctx = canvas?.getContext('2d', { alpha: false }) ?? null;
  const get = async (f) => {
    const r = await fetch(new URL('images/' + f, import.meta.url));
    if (!r.ok) throw new Error(`${f}: HTTP ${r.status}`);
    return new Uint8Array(await r.arrayBuffer());
  };
  const [module, manifest] = await Promise.all([
    WebAssembly.compileStreaming(fetch(new URL('emulator.wasm', import.meta.url))),
    get('manifest.json').then((b) => JSON.parse(new TextDecoder().decode(b))),
  ]);
  let got = 0;
  const p = manifest.profiles[profile];
  const total = [manifest.firmware, manifest.kernel, p?.initrd].reduce((s, f) => s + (manifest.sizes[f] ?? 0), 0);
  const img = await loadProfile(manifest, profile, async (f) => {
    const b = await get(f);
    got += b.length;
    post('progress', { got, total });
    return b;
  });
  vm = new VM(module, { ramMB: img.ramMB });
  vm.onError = (e) => post('error', { message: `디스크를 읽지 못했습니다: ${e.message}` });
  if (img.disk) {
    const { size, chunk, dir, empty = [], preload = [] } = img.disk;
    const zero = new Set(empty);
    const chunkData = async (i) => (zero.has(i) ? new Uint8Array(0) : gunzip(await get(`${dir}/${i}.gz`)));
    vm.attachDisk(size, chunk, chunkData);
    prefetch(preload, chunkData);
  }
  vm.boot({ ...img, args: [img.args, args].filter(Boolean).join(' ') });
  post('running', { ramMB: img.ramMB });
  stat = { t: performance.now(), insns: 0, busy: 0 };
  soon();
}

/** Loads chunks that a boot is known to need before the guest asks. */
async function prefetch(list, chunkData) {
  const queue = [...list];
  const lane = async () => {
    for (let i; (i = queue.shift()) !== undefined;) {
      if (vm.x.disk_has(i)) continue;
      try { vm.putChunk(i, await chunkData(i)); soon(); } catch { return; } // the guest will ask again
    }
  };
  await Promise.all(Array.from({ length: 6 }, lane));
}

self.onmessage = ({ data: d }) => {
  if (d.t === 'start') {
    start(d).catch((e) => post('error', { message: e.message }));
    return;
  }
  if (!vm || stopped) return;
  switch (d.t) {
    case 'uart': vm.uartIn(d.text); break;
    default: queueInput(d); return;
  }
  soon();
};

// The guest kernel keeps only about 30 key events per reader and drops the
// rest, so bursts are spread out instead of being delivered all at once.
const INPUT_MS = 8;
let input = [], lastInput = 0, inputTimer = 0;

function queueInput(d) {
  const last = input.at(-1);
  if (d.t === 'move' && last?.t === 'move') input[input.length - 1] = d; // only the latest counts
  else input.push(d);
  if (!inputTimer) feedInput();
}

function feedInput() {
  inputTimer = 0;
  if (stopped) return;
  const wait = lastInput + INPUT_MS - performance.now();
  if (wait <= 0) {
    // a movement travels together with the click that follows it
    let d;
    do {
      d = input.shift();
      if (d.t === 'move') vm.x.input_move(d.x, d.y);
      else if (d.t === 'key') vm.x.input_key(d.code, d.down ? 1 : 0);
      else if (d.t === 'wheel') vm.x.input_wheel(d.dx, d.dy);
    } while (d.t === 'move' && input.length);
    lastInput = performance.now();
    soon();
  }
  if (input.length) inputTimer = setTimeout(feedInput, Math.max(1, wait > 0 ? wait : INPUT_MS));
}
