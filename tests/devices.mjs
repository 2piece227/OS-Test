// Stage 4, Node part: root on the virtio disk, data integrity, input events
// and frame buffer contents.
import assert from 'node:assert/strict';
import { decodeEvents, FILL_SCREEN, screenDifferences } from './events.mjs';
import { bootProfile, Console, EXIT } from '../node/machine.mjs';

const m = await bootProfile('desktop', { extraArgs: 'nodesktop' });
const c = new Console(m);
await c.until('login: ', 120000);
c.send('root\n');
await c.until('# ');
const run = async (line, ms) => {
  const [status, out] = await c.cmd(line, ms);
  assert.equal(status, 0, `${line}: status ${status}\n${out}`);
  return out.trim();
};

// --- disk
await run('dmesg -n 1'); // keep kernel messages out of command output
assert.match(await run('grep " / " /proc/mounts'), /ext4 rw/);
const sums = await run(`dd if=/dev/urandom of=/root/big bs=64k count=320 2>/dev/null && sha256sum < /root/big \
  && sync && echo 3 > /proc/sys/vm/drop_caches && sha256sum < /root/big`, 180000);
const [s1, s2] = sums.split('\n');
assert.ok(/^[0-9a-f]{64}/.test(s1) && s1 === s2, 'checksum after dropping the page cache');
assert.ok(m.x.disk_stat(1) >= 20 << 20, 'data really went to the device');
assert.ok(m.x.disk_stat(0) >= 20 << 20, 'and came back from it');

// --- input
const names = await run('cat /sys/class/input/event*/device/name');
assert.equal(names, 'rvweb keyboard\nrvweb tablet');
const events = async (dev, act, count) => {
  // 24 bytes per event: timeval, type, code, value
  c.send(`head -c ${24 * count} /dev/input/${dev} | hexdump -v -e '1/1 "%02x"'; echo END\n`);
  await c.until('\n');
  for (let i = 0; i < 20; i++) await c.step();
  act();
  const out = await c.until('END');
  await c.until(/# $/);
  return decodeEvents(out);
};
assert.equal(await events('event0', () => { m.x.input_key(30, 1); m.x.input_key(30, 0); }, 4),
  '1 30 1;0 0 0;1 30 0;0 0 0;');
assert.equal(await events('event1', () => {
  m.x.input_move(12345, 23456); m.x.input_key(0x110, 1); m.x.input_key(0x110, 0); m.x.input_wheel(0, -1);
}, 9), '3 0 12345;3 1 23456;0 0 0;1 272 1;0 0 0;1 272 0;0 0 0;2 8 -1;0 0 0;');

// --- screen: write a pattern to the frame buffer, hash what the GPU shows
assert.equal(await run('cat /sys/class/graphics/fb0/virtual_size'), '1024,768');
const block = await run(FILL_SCREEN);
assert.deepEqual([m.x.gpu_info(0), m.x.gpu_info(1)], [1024, 768]);
const px = new Uint32Array(m.bytes(m.x.gpu_screen(), 1024 * 768 * 4).slice().buffer);
assert.equal(screenDifferences(px, block), 0, 'screen pixels');

c.send('poweroff\n');
await c.until('Power down', 60000).catch(() => {});
for (let i = 0; i < 200 && c.exit !== EXIT.POWEROFF; i++) await c.step();
assert.equal(c.exit, EXIT.POWEROFF);
console.log(`\ndevices: pass (${m.chunksLoaded} disk chunks fetched)`);
process.exit(0);
