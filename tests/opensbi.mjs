// Boots OpenSBI alone and checks that it recognises the machine.
// usage: node tests/opensbi.mjs [fw_jump.bin]
import { readFileSync } from 'node:fs';
import { Machine } from '../node/machine.mjs';

const fw = process.argv[2] ?? new URL('../build/br-out/images/fw_jump.bin', import.meta.url);
const m = new Machine({ ramMB: 64 });
const dtbLen = m.boot({ firmware: readFileSync(fw) });
let out = '';
// S mode starts at an empty address; stop when the banner is complete
for (let i = 0; i < 200 && !out.includes('Boot HART MEDELEG'); i++) {
  m.x.run(1_000_000);
  out += m.uartOut();
}
m.x.run(100_000);
out += m.uartOut();
console.log(out);
const want = [/OpenSBI v\d/, /Platform Name\s+: rvweb RISC-V/, /Platform Console Device\s+: uart8250/,
  /Platform Timer Device\s+: aclint-mtimer/, /Platform Shutdown Device\s+: \S+/, /Boot HART Base ISA\s+: rv64imafdc/,
  /Boot HART ISA Extensions\s+: .*sstc/, /Boot HART MEDELEG/];
const missing = want.filter((r) => !r.test(out));
for (const r of missing) console.log('missing:', r);
console.log(missing.length ? 'opensbi: FAIL' : `opensbi: pass (device tree ${dtbLen} bytes)`);
process.exit(missing.length ? 1 : 0);
