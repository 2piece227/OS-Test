// Stage 5: the remaining programs start from the menu, work, and close; the
// menu's Restart boots again.
import assert from 'node:assert/strict';
import { openPage } from './browser.mjs';

const b = await openPage('profile=desktop', { height: 960, scale: 2 });
const settle = (ms = 700) => b.page.waitForTimeout(ms);
const where = async (re) => {
  const line = (await b.waitRoot('DISPLAY=:0 xwininfo -root -tree', re)).split('\n').find((l) => re.test(l));
  const [, w, h, x, y] = /(\d+)x(\d+)\+-?\d+\+-?\d+\s+\+(-?\d+)\+(-?\d+)/.exec(line);
  return { w: +w, h: +h, x: +x, y: +y };
};
const menu = async (y) => { await b.click(14, 752); await settle(500); await b.click(60, y); };
const drag = async (re, x, y) => { // move a window out of the way
  await settle(1200);
  const w = await where(re);
  await b.drag(w.x + 20, w.y - 12, x + 20, y - 12);
  await settle(300);
  return where(re);
};
try {
  await b.serial(/rvweb: desktop ready/);
  await b.login();
  await settle();
  await menu(707);
  await where(/"XTerm"/);
  await drag(/"XTerm"/, 250, 60);
  await menu(635);
  const calc = await drag(/"XCalc"/, 60, 330);
  await menu(659);
  await drag(/"XClock"/, 790, 520);
  await menu(683);
  const web = await where(/"Dillo"/i);
  assert.ok(web.w > 300);
  await settle(2500);
  await b.shot('stage5-8-apps.png');
  // close the calculator with its close button; the process must end
  await b.click(260, 752); // its taskbar button brings it to the front
  await settle(400);
  await b.click(calc.x + calc.w - 11, calc.y - 13);
  await b.waitRoot('pidof xcalc || echo gone', /^gone$/);
  await b.click(14, 752);
  await settle(500);
  await b.click(60, 755);
  await settle(500);
  await b.page.keyboard.press('ArrowRight');
  await b.page.keyboard.press('Enter');
  // the page starts a new log when the machine restarts
  await b.page.waitForFunction(() => !window.rvweb.serial.includes('pidof xcalc'), null, { timeout: 30000 });
  await b.serial(/rvweb: desktop ready/, 90000);
  assert.deepEqual(b.errors, []);
  console.log('browser-apps: pass');
} catch (e) {
  await b.shot('failure.png');
  console.log((await b.text()).slice(-1500), b.errors);
  console.error(e);
  process.exitCode = 1;
} finally { await b.close(); }
