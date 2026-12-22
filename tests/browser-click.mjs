// Icons on the desktop: hovering marks them, one click, a double click or a
// tap opens the program exactly once, and dragging away cancels.
import assert from 'node:assert/strict';
import { openPage } from './browser.mjs';

const MARK = 0xb56f2f; // selection colour, as the canvas stores it
const icons = [['Terminal', 'xterm'], ['Files', 'rvfiles'], ['Editor', 'rvedit'], ['Calculator', 'xcalc'], ['Clock', 'xclock'], ['Welcome', 'dillo']];
const y = (i) => 40 + 88 * i;
const b = await openPage('profile=desktop', { touch: true });
const count = async (prog) => Number(await b.root(`pidof ${prog} | wc -w`));
const marked = async () => {
  const p = await b.canvas();
  return icons.findIndex((_, i) => {
    let n = 0;
    for (let v = y(i) + 30; v < y(i) + 50; v++) for (let x = 16; x < 108; x++) if (p[v * 1024 + x] === MARK) n++;
    return n > 100;
  });
};
const pointer = () => b.page.evaluate(() => window.rvweb.canvas.style.cursor);
const wait = (ms) => b.page.waitForTimeout(ms);
const clean = async () => { await b.root(`killall ${icons.map((i) => i[1]).join(' ')} 2>/dev/null; true`); await wait(700); };
try {
  await b.serial(/rvweb: desktop ready/);
  await b.login();
  await wait(500);
  const plain = await pointer();
  await b.move(62, y(2));
  await wait(400);
  assert.equal(await marked(), 2, 'hovering marks the icon');
  assert.notEqual(await pointer(), plain, 'and changes the cursor');
  const hand = await pointer();

  const acts = {
    click: (i) => b.click(62, y(i)),
    'double click': (i) => b.click(62, y(i), { clickCount: 2 }),
    tap: (i) => b.tap(62, y(i)),
  };
  for (const [name, act] of Object.entries(acts)) {
    for (const [i, [label, prog]] of icons.entries()) {
      if (name !== 'click' && i % 3) continue;
      await act(i);
      if (name === 'click' && i === 0) { await wait(250); assert.notEqual(await pointer(), hand, 'busy cursor'); }
      await wait(1600);
      assert.equal(await count(prog), 1, `${name} on ${label}`);
      await clean();
    }
  }
  await b.drag(62, y(4), 500, 300);
  await wait(1200);
  assert.equal(await count('xclock'), 0, 'dragging away cancels');
  assert.deepEqual(b.errors, []);
  console.log('browser-click: pass');
} catch (e) {
  await b.shot('failure.png');
  console.error(e);
  process.exitCode = 1;
} finally {
  await b.close();
}
