// Measures boot time to the first complete desktop picture in Chromium.
// Every run uses a fresh browser with an empty cache.
// usage: node tests/boot-time.mjs [runs=5] [label] [query]
import { appendFileSync } from 'node:fs';
import { cpus } from 'node:os';
import { openPage } from './browser.mjs';

const runs = Number(process.argv[2] ?? 5), label = process.argv[3] ?? '', query = process.argv[4] ?? 'profile=desktop';
const rows = [];
for (let i = 0; i < runs; i++) {
  const b = await openPage(query);
  await b.serial(/rvweb: desktop ready/, 60000);
  await b.page.waitForTimeout(1100); // let the statistics arrive
  const r = await b.page.evaluate(() => ({ steps: window.rvweb.steps, stats: window.rvweb.stats }));
  rows.push({ ...r.steps, insns: r.stats.insns / 1e6, chunks: r.stats.chunks });
  await b.close();
}
const median = (a) => a.sort((x, y) => x - y)[a.length >> 1];
const out = {};
for (const k of Object.keys(rows[0])) out[k] = Math.round(median(rows.map((r) => r[k])));
const all = rows.map((r) => (r['데스크톱'] / 1000).toFixed(2)).join(' ');
const line = `| ${label} | ${(out['데스크톱'] / 1000).toFixed(2)} | ${all} | ${out['커널']} / ${out['사용자 공간']} | ${out.insns} | ${out.chunks} |`;
console.log(`${cpus()[0].model}, ${runs} runs`);
console.log('| change | desktop, median s | runs | kernel / userspace ms | M instructions | chunks |');
console.log(line);
if (label) appendFileSync(new URL('../logs/stage6-boot-time.md', import.meta.url), line + '\n');
