// Runs the bare-metal device tests on emulator.wasm in real time.
import { readFileSync } from 'node:fs';
import { Machine, EXIT } from '../node/machine.mjs';

const m = new Machine({ ramMB: 16, virtualTime: false });
const { entry } = m.loadElf(readFileSync(new URL('../build/bare/devices.elf', import.meta.url)));
m.x.set_reg(32, BigInt(entry));
let out = '', sent = false, code = 0;
const t0 = performance.now();
while (performance.now() - t0 < 20000) {
  code = m.x.run(1_000_000);
  const s = m.uartOut();
  process.stdout.write(s);
  out += s;
  if (!sent && out.includes('send x')) { m.uartIn('x'); sent = true; }
  if (code === EXIT.POWEROFF) break;
}
const ok = code === EXIT.POWEROFF && out.includes('ALL PASSED 0');
console.log(ok ? 'bare: pass' : `bare: FAIL (exit ${code}, pc 0x${m.reg(32).toString(16)})`);
process.exit(ok ? 0 : 1);
