// Stage 4, browser part: key and pointer events reach /dev/input unchanged and
// the canvas shows exactly the pixels the guest wrote.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { openPage } from './browser.mjs';

const b = await openPage('profile=desktop&args=nodesktop');
try {
  await b.serial(/login: $/);
  await b.login();
  await b.root('for i in 0 1; do cat /dev/input/event$i > /tmp/ev$i & done; sleep 0.5');
  await b.page.locator('#stage canvas').focus();
  await b.page.keyboard.press('a');
  await b.page.keyboard.press('Shift+ArrowLeft');
  await b.page.keyboard.press('F5');
  await b.move(0, 0);
  await b.move(512, 384);
  await b.page.mouse.down({ button: 'right' });
  await b.page.mouse.up({ button: 'right' });
  await b.page.mouse.wheel(0, 100);
  const dump = (n) => b.root(`sleep 0.5; hexdump -v -e '16/1 "" 2/2 "%d " 1/4 "%d;"' /tmp/ev${n}`);
  const list = (s) => s.split(';').filter((e) => e && !e.startsWith('0 0'));
  assert.deepEqual(list(await dump(0)), ['1 30 1', '1 30 0', '1 42 1', '1 105 1', '1 105 0', '1 42 0', '1 63 1', '1 63 0']);
  const ev = list(await dump(1));
  const pos = (axis) => ev.filter((e) => e.startsWith(`3 ${axis} `)).map((e) => +e.split(' ')[2]);
  assert.ok(Math.abs(pos(0).at(-1) - 512.5 / 1024 * 32767) < 40, `x ${pos(0)}`);
  assert.ok(Math.abs(pos(1).at(-1) - 384.5 / 768 * 32767) < 40, `y ${pos(1)}`);
  assert.deepEqual(ev.filter((e) => !e.startsWith('3')), ['1 273 1', '1 273 0', '2 8 -1']);

  // A full screen of "random" pixels, taken from a file, against the canvas.
  await b.root(`printf '\\033[?25l' > /dev/tty1; echo 0 > /sys/class/graphics/fbcon/cursor_blink; cat /lib/libc.so.6 /bin/busybox /lib/libc.so.6 /lib/libc.so.6 | head -c 3145728 > /tmp/p; cat /tmp/p > /dev/fb0; sleep 1`);
  const guest = await b.root(`hexdump -v -e '3/1 "%02x" 1/1 ""' /tmp/p | sha256sum`, 120000);
  const px = await b.canvas();
  assert.equal(px.length, 1024 * 768);
  // canvas is RGB in the low bytes, the file is BGR
  const hex = px.map((v) => (((v & 255) << 16) | (v & 0xff00) | (v >> 16)).toString(16).padStart(6, '0'));
  const bgr = hex.map((h) => h.slice(4, 6) + h.slice(2, 4) + h.slice(0, 2)).join('');
  assert.equal(createHash('sha256').update(bgr).digest('hex'), guest.slice(0, 64), 'canvas pixels');
  assert.ok(new Set(px).size > 1000);
  assert.deepEqual(b.errors, []);
  writeFileSync(new URL('../logs/stage4-browser-serial.log', import.meta.url), (await b.text()).replaceAll('\r', ''));
  console.log('browser-devices: pass');
} catch (e) {
  await b.shot('failure.png');
  console.log((await b.text()).slice(-2500), b.errors);
  console.error(e);
  process.exitCode = 1;
} finally { await b.close(); }
