// Helpers for driving the page in headless Chromium.
import { createRequire } from 'node:module';
import { mkdirSync } from 'node:fs';
import { serve } from '../node/serve.mjs';

const { chromium } = createRequire(import.meta.url)('playwright');

export async function openPage(query, { width = 1280, height = 900, scale = 1 } = {}) {
  const server = await serve();
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale });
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
  return api;
}
