// Runs riscv-tests on emulator.wasm.
// usage: node tests/riscv-tests.mjs [--stage 1|2] [name-filter]
import { readFileSync } from 'node:fs';
import { Machine } from '../node/machine.mjs';

const root = new URL('../build/', import.meta.url);
const args = process.argv.slice(2);
const stage = args[0] === '--stage' ? Number(args.splice(0, 2)[1]) : 2;
const filter = args[0] ?? '';

// Needs a page table: belongs to stage 2.
const NEEDS_MMU = new Set(['rv64si-p-dirty']);
let names = readFileSync(new URL('riscv-tests.list', root), 'utf8').trim().split('\n');
if (stage === 1) names = names.filter((n) => n.includes('-p-') && !NEEDS_MMU.has(n));
names = names.filter((n) => n.includes(filter));

const LIMIT = 20_000_000;
function runOne(name) {
  const m = new Machine({ ramMB: 16 });
  const { entry, symbols } = m.loadElf(readFileSync(new URL('riscv-tests/isa/' + name, root)));
  m.x.set_reg(32, BigInt(entry));
  const tohost = symbols.get('tohost') - 0x80000000;
  for (let n = 0; n < LIMIT; n += 20000) {
    const code = m.x.run(20000);
    if (code === 1) m.x.idle_skip();
    const ram = new DataView(m.x.memory.buffer, m.x.ram_ptr());
    const v = ram.getBigUint64(tohost, true);
    if (v === 1n) return 'pass';
    if (v !== 0n) return `FAIL test ${v >> 1n} (tohost=${v})`;
  }
  return `TIMEOUT pc=0x${m.reg(32).toString(16)} mcause=${m.reg(34)} mepc=0x${m.reg(37).toString(16)}`;
}

const groups = new Map();
let failed = 0;
for (const name of names) {
  let r;
  try { r = runOne(name); } catch (e) { r = 'CRASH ' + e.message; }
  const g = name.split('-').slice(0, 2).join('-');
  const s = groups.get(g) ?? [0, 0];
  s[1]++;
  if (r === 'pass') s[0]++;
  else { failed++; console.log(`${name}: ${r}`); }
  groups.set(g, s);
}
for (const [g, [ok, all]] of groups) console.log(`${g.padEnd(10)} ${ok}/${all}`);
console.log(`total ${names.length - failed}/${names.length} passed`);
process.exit(failed || !names.length ? 1 : 0);
