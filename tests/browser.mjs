// Helpers for driving the page in headless Chromium.
import { createRequire } from 'node:module';
import { mkdirSync } from 'node:fs';
import { serve } from '../node/serve.mjs';

const { chromium } = createRequire(import.meta.url)('playwright');

export async function openPage(query, { width = 1280, height = 900, scale = 1, hook = null, touch = false } = {}) {
  const server = await serve(0, hook);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale, hasTouch: touch });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.goto(`http://127.0.0.1:${server.address().port}/?${query}`);
  mkdirSync(new URL('../logs/', import.meta.url), { recursive: true });
  const api = {
    page, browser, errors,
    /** Waits until the guest's serial output matches. */
    serial: (re, timeout = 120000) => page.waitForFunction(
      ([s, f]) => new RegExp(s, f).test(window.rvweb.serial), [re.source, re.flags], { timeout, polling: 100 }),
    text: () => page.evaluate(() => window.rvweb.serial),
    shot: (name) => page.screenshot({ path: new URL(`../logs/${name}`, import.meta.url).pathname }),
    close: async () => { await browser.close(); server.close(); },
  };
  // --- screen, in guest pixels
  const at = async (x, y) => {
    const r = await page.locator('#stage canvas').boundingBox();
    const [w, h] = await page.evaluate(() => [window.rvweb.canvas.width, window.rvweb.canvas.height]);
    return [r.x + (x + 0.5) * r.width / w, r.y + (y + 0.5) * r.height / h];
  };
  api.move = async (x, y, steps = 1) => page.mouse.move(...await at(x, y), { steps });
  api.click = async (x, y, opt = {}) => { await api.move(x, y); await page.mouse.click(...await at(x, y), { delay: 40, ...opt }); };
  api.tap = async (x, y) => page.touchscreen.tap(...await at(x, y));
  api.drag = async (x0, y0, x1, y1) => {
    await api.move(x0, y0); await page.mouse.down();
    await api.move(x0 + 1, y0); // the window manager starts dragging at the first movement
    await page.waitForTimeout(150);
    for (let i = 1; i <= 20; i++) {
      await api.move(x0 + (x1 - x0) * i / 20, y0 + (y1 - y0) * i / 20);
      await page.waitForTimeout(15);
    }
    await page.mouse.up();
  };
  api.canvas = () => page.evaluate(() => {
    const shown = window.rvweb.canvas;
    // The worker owns the canvas, so copy what is displayed.
    const c = new OffscreenCanvas(shown.width, shown.height);
    c.getContext('2d').drawImage(shown, 0, 0);
    return Array.from(new Uint32Array(c.getContext('2d').getImageData(0, 0, c.width, c.height).data.buffer), (v) => v & 0xffffff);
  });
  /** Types with a real Shift key; Playwright's own type() leaves it out. */
  api.type = async (text) => {
    for (const ch of text) {
      const shift = /[A-Z~!@#$%^&*()_+{}|:"<>?]/.test(ch);
      if (shift) await page.keyboard.down('Shift');
      await page.keyboard.press(ch === '\n' ? 'Enter' : ch === ' ' ? 'Space' : ch);
      if (shift) await page.keyboard.up('Shift');
    }
  };
  // --- commands on the serial console, independent of what the screen shows
  let n = 0;
  api.root = async (line, timeout = 60000) => {
    const tag = `@${++n}@`;
    await page.evaluate((t) => window.rvweb.post({ t: 'uart', text: t }), `echo "${tag}<"; ${line}; echo "${tag}$?${tag}"\n`);
    const re = new RegExp(`\\n${tag}<\\r?\\n([^]*?)${tag}(\\d+)${tag}`);
    await api.serial(re, timeout);
    const m = re.exec(await api.text());
    if (m[2] !== '0') throw new Error(`${line}: status ${m[2]}\n${m[1]}`);
    return m[1].replaceAll('\r', '').trim();
  };
  api.login = async () => {
    await page.evaluate(() => window.rvweb.post({ t: 'uart', text: '\n' }));
    await api.serial(/login: $/);
    await page.evaluate(() => window.rvweb.post({ t: 'uart', text: 'root\n' }));
    await api.serial(/# $/);
  };
  /** Polls a serial command until its output matches. */
  api.waitRoot = async (line, re, timeout = 30000) => {
    const end = Date.now() + timeout;
    for (;;) {
      const out = await api.root(`${line} || true`);
      if (re.test(out)) return out;
      if (Date.now() > end) throw new Error(`${line}: never matched ${re}; last output:\n${out}`);
      await page.waitForTimeout(200);
    }
  };
  return api;
}
