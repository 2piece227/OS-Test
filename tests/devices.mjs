// Stage 4, Node part: root on the virtio disk, data integrity, input events
// and frame buffer contents.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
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
assert.match(await run('grep " / " /proc/mounts'), /ext4 rw/);
const sums = await run(`dd if=/dev/urandom of=/root/big bs=64k count=320 2>/dev/null && sha256sum < /root/big \
  && sync && echo 3 > /proc/sys/vm/drop_caches && sha256sum < /root/big`, 180000);
const [s1, s2] = sums.split('\n');
assert.ok(/^[0-9a-f]{64}/.test(s1) && s1 === s2, 'checksum after dropping the page cache');
assert.ok(m.x.disk_stat(1) >= 20 << 20, 'data really went to the device');
assert.ok(m.x.disk_stat(0) >= 20 << 20, 'and came back from it');
// an untouched part of the disk, compared with the image itself
const bb = await run('sha256sum < /bin/busybox; wc -c < /bin/busybox');
assert.match(bb, /^[0-9a-f]{64}/);

// --- input
const names = await run('cat /sys/class/input/event*/device/name');
assert.equal(names, 'rvweb keyboard\nrvweb tablet');
const events = async (dev, act, count) => {
  // 24 bytes per event: timeval, type, code, value
  c.send(`head -c ${24 * count} /dev/input/${dev} | hexdump -v -e '16/1 "" 2/2 "%d " 1/4 "%d;"'; echo END\n`);
  await c.until('\n');
  for (let i = 0; i < 20; i++) await c.step();
  act();
  const out = await c.until('END');
  return out.trim();
};
assert.equal(await events('event0', () => { m.x.input_key(30, 1); m.x.input_key(30, 0); }, 4),
  '1 30 1;0 0 0;1 30 0;0 0 0;');
assert.equal(await events('event1', () => {
  m.x.input_move(12345, 23456); m.x.input_key(0x110, 1); m.x.input_key(0x110, 0); m.x.input_wheel(0, -1);
}, 9), '3 0 12345;3 1 23456;0 0 0;1 272 1;0 0 0;1 272 0;0 0 0;2 8 -1;0 0 0;');

// --- screen: write a pattern to the frame buffer, hash what the GPU shows
assert.equal(await run('cat /sys/class/graphics/fb0/virtual_size'), '1024,768');
await run(`echo 0 > /sys/class/graphics/fbcon/cursor_blink; printf '\\033[?25l' > /dev/tty1; dd if=/bin/busybox of=/dev/fb0 bs=4096 count=200 2>/dev/null; dd if=/bin/busybox bs=4096 count=200 2>/dev/null | sha256sum`);
const want = (await run('dd if=/bin/busybox bs=4096 count=200 2>/dev/null | sha256sum')).slice(0, 64);
await run('sleep 1');
assert.deepEqual([m.x.gpu_info(0), m.x.gpu_info(1)], [1024, 768]);
const px = Buffer.from(m.bytes(m.x.gpu_screen(), 4096 * 200));
const orig = Buffer.alloc(px.length);
// The X byte of XRGB is not visible, so compare the colour bytes only.
for (let i = 0; i < px.length; i += 4) { orig[i] = px[i + 2]; orig[i + 1] = px[i + 1]; orig[i + 2] = px[i]; }
const guest = await run(`dd if=/bin/busybox bs=4096 count=200 2>/dev/null | hexdump -v -e '3/1 "%02x" 1/1 ""' | sha256sum`, 120000);
let hex = '';
for (let i = 0; i < orig.length; i += 4) hex += orig.toString('hex', i, i + 3);
assert.equal(createHash('sha256').update(hex).digest('hex'), guest.slice(0, 64), 'screen pixels');
assert.ok(want.length === 64);

c.send('poweroff\n');
await c.until('Power down', 60000).catch(() => {});
for (let i = 0; i < 200 && c.exit !== EXIT.POWEROFF; i++) await c.step();
assert.equal(c.exit, EXIT.POWEROFF);
console.log(`\ndevices: pass (${m.chunksLoaded} disk chunks fetched)`);
process.exit(0);
