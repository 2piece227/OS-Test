// Emulation speed on bare-metal workloads. Checksums must match the values
// QEMU computes for the same ELF.
import { readFileSync } from 'node:fs';
import { Machine, EXIT } from '../node/machine.mjs';

const WANT = JSON.parse(readFileSync(new URL('bench/expected.json', import.meta.url)));
const m = new Machine({ ramMB: 16, virtualTime: false });
const { entry } = m.loadElf(readFileSync(new URL('../build/bare/bench.elf', import.meta.url)));
m.x.set_reg(32, BigInt(entry));
let out = '';
while (m.x.run(5_000_000) !== EXIT.POWEROFF) out += m.uartOut();
out += m.uartOut();
let bad = 0, insns = 0, secs = 0;
for (const l of out.trim().split('\n')) {
  const [name, n, t, sum] = l.split(' ');
  const ok = WANT[name] === sum;
  if (!ok) bad++;
  insns += +n; secs += t / 1e7;
  console.log(`${name.padEnd(8)} ${(n / (t / 1e7) / 1e6).toFixed(0).padStart(5)} MIPS  ${ok ? 'checksum ok' : `WRONG ${sum}, expected ${WANT[name]}`}`);
}
console.log(`total    ${(insns / secs / 1e6).toFixed(0).padStart(5)} MIPS`);
process.exit(bad ? 1 : 0);
