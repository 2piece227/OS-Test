// Boots the desktop in Node, records the order in which the guest reads its
// disk, and packs those chunks into one file that the page fetches ahead.
import { readFileSync, writeFileSync } from 'node:fs';
import { gunzipSync, gzipSync } from 'node:zlib';
import { bootProfile, Console } from '../node/machine.mjs';

const m = await bootProfile('desktop');
const c = new Console(m, { echo: false });
await c.until('rvweb: desktop ready', 120000);
const file = new URL('../web/images/manifest.json', import.meta.url);
const manifest = JSON.parse(readFileSync(file));
const disk = manifest.profiles.desktop.disk;
const empty = new Set(disk.empty);
disk.preload = m.chunkOrder.filter((i) => !empty.has(i));
const parts = disk.preload.map((i) => gunzipSync(readFileSync(new URL(`../web/images/${disk.dir}/${i}.gz`, import.meta.url))));
const packed = gzipSync(Buffer.concat(parts), { level: 9 });
disk.bundle = 'boot.bin.gz';
manifest.sizes[disk.bundle] = packed.length;
writeFileSync(new URL('../web/images/' + disk.bundle, import.meta.url), packed);
writeFileSync(file, JSON.stringify(manifest) + '\n');
console.log(`boot bundle: ${disk.preload.length} chunks, ${packed.length} bytes`);
process.exit(0);
