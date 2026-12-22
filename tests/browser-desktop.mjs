// Stage 5: uses the desktop like a person would, with mouse and keyboard on
// the canvas. Results are checked on the serial console, not on the screen.
import assert from 'node:assert/strict';
import { writeFileSync } from 'node:fs';
import { openPage } from './browser.mjs';

const b = await openPage('profile=desktop', { height: 960, scale: 2 });
const settle = (ms = 700) => b.page.waitForTimeout(ms);
const windows = 'DISPLAY=:0 xwininfo -root -tree';
/** Position of a window's client area on the screen. */
const where = async (re) => {
  const line = (await b.waitRoot(windows, re)).split('\n').find((l) => re.test(l));
  const [, w, h, x, y] = /(\d+)x(\d+)\+-?\d+\+-?\d+\s+\+(-?\d+)\+(-?\d+)/.exec(line);
  return { w: +w, h: +h, x: +x, y: +y };
};
try {
  await b.serial(/rvweb: desktop ready/);
  await b.login();
  await settle();
  await b.shot('stage5-1-desktop.png');

  // start menu, terminal
  await b.click(14, 752);
  await settle();
  await b.shot('stage5-2-menu.png');
  await b.click(60, 539);
  let w = await where(/"XTerm"/);
  await b.waitRoot('test -e /dev/pts/0 && echo yes', /yes/);
  await settle(1500); // until the shell has printed its prompt
  await b.type('id -un > made-here.txt; uname -m >> made-here.txt; ls -l; cat made-here.txt\n');
  await b.waitRoot('cat /home/user/made-here.txt', /^user\nriscv64$/);
  await settle();
  await b.shot('stage5-3-terminal.png');

  // move the window by its title bar
  w = await where(/"XTerm"/); // again, now that it has its frame
  await b.drag(w.x + 100, w.y - 12, w.x + 400, w.y + 188);
  await settle();
  const moved = await where(/"XTerm"/);
  assert.ok(Math.abs(moved.x - w.x - 300) <= 2 && Math.abs(moved.y - w.y - 200) <= 2, `window moved by ${moved.x - w.x},${moved.y - w.y}`);
  await b.shot('stage5-4-moved.png');

  // file manager: open notes.txt by double click
  await b.click(61, 128, { clickCount: 2 });
  w = await where(/"Rvfiles"/);
  await settle(1000);
  w = await where(/"Rvfiles"/);
  await b.shot('stage5-5-files.png');
  const names = (await b.root('ls /home/user | cat')).split(/\s+/);
  const row = names.sort((a, c) => a.toLowerCase() < c.toLowerCase() ? -1 : 1).indexOf('notes.txt');
  await b.click(w.x + 80, w.y + 106 + 22 * row, { clickCount: 2 });
  w = await where(/notes\.txt.*"Rvedit"/);
  await settle(1000);
  w = await where(/notes\.txt.*"Rvedit"/);

  // editor: change and save
  await b.click(w.x + 300, w.y + 200);
  await b.page.keyboard.press('Control+Home');
  await b.type('Edited in a browser tab.\n');
  await b.page.keyboard.press('Control+s');
  await b.waitRoot('head -1 /home/user/notes.txt', /^Edited in a browser tab\.$/);
  await settle();
  await b.shot('stage5-6-editor.png');

  assert.equal((await b.root('ls -l /home/user/notes.txt')).split(/\s+/)[2], 'user');
  const load = await b.page.evaluate(async () => { await new Promise((r) => setTimeout(r, 3000)); return window.rvweb.stats.load; });
  writeFileSync(new URL('../logs/stage5-memory.txt', import.meta.url), await b.root('free -m; ps -o pid,user,rss,args') + '\n');

  // power menu, clean shutdown
  await b.click(14, 752);
  await settle();
  await b.click(60, 755);
  await settle();
  await b.shot('stage5-7-power.png');
  await b.page.keyboard.press('ArrowRight');
  await b.page.keyboard.press('ArrowDown');
  await b.page.keyboard.press('Enter');
  await b.page.waitForFunction(() => window.rvweb.state === 'off', null, { timeout: 40000 });
  assert.match(await b.text(), /reboot: Power down/);
  const steps = await b.page.evaluate(() => window.rvweb.steps);
  writeFileSync(new URL('../logs/stage5-browser-serial.log', import.meta.url), (await b.text()).replaceAll('\r', ''));
  assert.deepEqual(b.errors, []);
  console.log('browser-desktop: pass', JSON.stringify(steps), `idle load ${(load * 100).toFixed(1)}%`);
} catch (e) {
  await b.shot('failure.png');
  console.log((await b.text()).slice(-2500), b.errors);
  console.error(e);
  process.exitCode = 1;
} finally { await b.close(); }
