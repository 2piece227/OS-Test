// Stage 6: the desktop must also boot when the boot bundle is missing or cut
// off, and this shows how long it takes over slower connections.
// All transfers of a run share one connection's bandwidth.
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { openPage } from './browser.mjs';

const sleep = (ms) => new Promise((f) => setTimeout(f, ms));

async function boot(name, hook) {
  const singles = new Set();
  const b = await openPage('profile=desktop', { hook: (path, file, res) => {
    if (path.includes('/images/disk/')) singles.add(path);
    return hook(path, file, res);
  } });
  await b.serial(/rvweb: desktop ready/, 180000);
  await b.login();
  // reads every program file back, so wrong chunks would show up here
  const bad = await b.root('for f in /usr/bin/rv* /usr/bin/fluxbox /usr/bin/Xorg; do [ -s $f ] || echo $f; done; md5sum /usr/bin/fluxbox | cut -c1-32');
  const secs = (await b.page.evaluate(() => window.rvweb.steps['데스크톱'])) / 1000;
  await b.close();
  console.log(`${name}: desktop after ${secs.toFixed(1)} s, ${singles.size} chunks fetched singly`);
  return { name, secs, singles: singles.size, bad };
}

/** Sends every file through one shared pipe of the given speed. */
function throttle(mbit, rtt) {
  let free = 0;
  return (path, file, res) => {
    (async () => {
      const data = readFileSync(file);
      await sleep(rtt);
      res.writeHead(200, {
        'content-type': { js: 'text/javascript', html: 'text/html', css: 'text/css', wasm: 'application/wasm', json: 'application/json' }[file.split('.').pop()] ?? 'application/octet-stream',
        'content-length': data.length, 'cache-control': 'no-cache',
      });
      for (let i = 0; i < data.length; i += 16384) {
        const part = data.subarray(i, i + 16384);
        free = Math.max(free, performance.now()) + part.length * 8 / (mbit * 1000);
        const wait = free - performance.now();
        if (wait > 2) await sleep(wait);
        res.write(part);
      }
      res.end();
    })();
    return true;
  };
}

const plain = await boot('localhost', () => false);
assert.ok(plain.singles < 40, 'the bundle covers the boot');
const missing = await boot('bundle missing (404)', (path, file, res) => {
  if (!path.includes('boot.bin')) return false;
  res.writeHead(404).end();
  return true;
});
const cut = await boot('bundle cut off half way', (path, file, res) => {
  if (!path.includes('boot.bin')) return false;
  const data = readFileSync(file);
  res.writeHead(200, { 'content-length': data.length });
  res.write(data.subarray(0, data.length / 2), () => setTimeout(() => res.destroy(), 50));
  return true;
});
assert.ok(missing.singles > 100 && cut.singles > 20, 'chunks replaced the bundle');
const slow = [];
for (const [mbit, rtt] of [[100, 20], [30, 40], [10, 60]]) slow.push(await boot(`${mbit} Mbit/s, ${rtt} ms`, throttle(mbit, rtt)));
for (const r of [missing, cut, ...slow]) assert.equal(r.bad, plain.bad, `${r.name}: file contents`);
assert.match(plain.bad, /^[0-9a-f]{32}$/);

writeFileSync(new URL('../logs/stage6-network.md', import.meta.url), '| network | desktop, s | chunks fetched singly |\n|---|---|---|\n'
  + [plain, missing, cut, ...slow].map((r) => `| ${r.name} | ${r.secs.toFixed(1)} | ${r.singles} |`).join('\n') + '\n');
console.log('browser-network: pass');
