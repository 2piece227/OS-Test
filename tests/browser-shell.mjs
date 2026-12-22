// Stage 3: boots Linux in Chromium and uses the shell through the terminal.
import assert from 'node:assert/strict';
import { writeFileSync } from 'node:fs';
import { openPage } from './browser.mjs';

const b = await openPage('profile=shell', { scale: 2 });
try {
  await b.serial(/login: $/);
  await b.page.locator('#terminal').click();
  const type = async (s) => { await b.page.keyboard.type(s); await b.page.keyboard.press('Enter'); };
  await type('root');
  await b.serial(/# $/);
  await type('uname -a');
  await b.serial(/Linux rvweb .* riscv64 GNU\/Linux/);
  await type('head -6 /proc/cpuinfo');
  await b.serial(/isa\s+: rv64imafdc/);
  await type('echo $((6 * 7)) > /tmp/x; echo "answer=$(cat /tmp/x)"');
  await b.serial(/answer=42/);
  await b.page.keyboard.type('echo mistake');
  for (let i = 0; i < 7; i++) await b.page.keyboard.press('Backspace');
  await type('edited');
  await b.serial(/\nedited\r?\n/);
  await type('vi /tmp/x');
  await b.page.waitForFunction(() => window.rvweb.term.screen.toString().includes('/tmp/x 1/1'));
  await b.page.keyboard.type(':q!');
  await b.page.keyboard.press('Enter');
  await b.page.waitForFunction(() => /# $/.test(window.rvweb.term.screen.toString() + ' '));
  const shown = await b.page.evaluate(() => document.querySelector('.term-lines').innerText);
  assert.match(shown, /answer=42/, 'the page really displays the text');
  await b.page.waitForTimeout(2500);
  const stats = await b.page.evaluate(() => window.rvweb.stats);
  assert.ok(stats.load < 0.1, `idle load ${stats.load}`);
  await b.shot('stage3-browser.png');
  const steps = await b.page.evaluate(() => window.rvweb.steps);
  await type('poweroff');
  await b.page.waitForFunction(() => window.rvweb.state === 'off', null, { timeout: 30000 });
  writeFileSync(new URL('../logs/stage3-browser-serial.log', import.meta.url), (await b.text()).replaceAll('\r', ''));
  assert.deepEqual(b.errors, []);
  console.log('browser-shell: pass', JSON.stringify(steps), `idle load ${(stats.load * 100).toFixed(1)}%`);
} catch (e) {
  await b.shot('failure.png');
  console.log((await b.text()).slice(-3000));
  console.log('page errors:', b.errors);
  console.error(e);
  process.exitCode = 1;
} finally {
  await b.close();
}
