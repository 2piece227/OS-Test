// Stage 3: boots Linux to a shell in Node and works in it.
import assert from 'node:assert/strict';
import { bootProfile, Console, EXIT } from '../node/machine.mjs';

const m = await bootProfile('shell');
const c = new Console(m);
await c.until(/OpenSBI v/);
await c.until(/Linux version/);
await c.until('login: ', 120000);
const tLogin = c.seconds();
c.send('root\n');
await c.until('# ');

const run = async (line, ms) => {
  const [status, out] = await c.cmd(line, ms);
  assert.equal(status, 0, `${line}: status ${status}`);
  return out;
};
assert.match(await run('uname -a'), /Linux rvweb 6\.18\.\d+-rvweb .*riscv64/);
const cpu = await run('cat /proc/cpuinfo');
assert.match(cpu, /isa\s*: rv64imafdc/);
assert.match(cpu, /mmu\s*: sv39/);
await run('dd if=/dev/urandom of=/tmp/a bs=64k count=64 2>/dev/null');
await run('cp /tmp/a /tmp/b && cmp /tmp/a /tmp/b');
assert.equal((await run('echo "안녕 riscv" > /tmp/t && cat /tmp/t')).trim(), Buffer.from('안녕 riscv').toString());
assert.equal((await run('i=0; s=0; while [ $i -lt 2000 ]; do s=$((s+i)); i=$((i+1)); done; echo $s')).trim(), '1999000');
// floating point through awk
assert.equal((await run(`awk 'BEGIN { printf "%.10f", 355 / 113 * 0.1 + 2.5e3 / 7 }'`)).trim(), (355 / 113 * 0.1 + 2.5e3 / 7).toFixed(10));
// timers: sleep must take about as long as it says
const [, s] = [0, await run('a=$(date +%s); sleep 2; echo $(($(date +%s)-a))')];
assert.ok([2, 3].includes(Number(s)), `sleep 2 took ${s}`);
const year = Number((await run('hwclock -r -u 2>/dev/null | grep -o 20.. | head -1; date +%Y')).trim().split('\n').pop());
assert.equal(year, new Date().getUTCFullYear());
assert.match(await run('grep -E "virtio|ttyS0|riscv-timer" /proc/interrupts'), /ttyS0/);

// an idle guest must leave the host alone
const n0 = m.instructions(), t0 = performance.now();
while (performance.now() - t0 < 2000) await c.step();
const idle = (m.instructions() - n0) / 2;
assert.ok(idle < 3e6, `idle guest runs ${idle} instructions per second`);

c.send('poweroff\n');
await c.until('reboot: Power down', 30000).catch(() => {});
for (let i = 0; i < 100 && c.exit !== EXIT.POWEROFF; i++) await c.step();
assert.equal(c.exit, EXIT.POWEROFF);
console.log(`\nboot-shell: pass (login prompt after ${tLogin.toFixed(1)}s, idle ${(idle / 1e6).toFixed(2)}M instructions/s)`);
process.exit(0);
