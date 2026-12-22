// Turns Buildroot output into what the web page serves (web/images).
// usage: node scripts/pack-images.mjs base|desktop
import { mkdirSync, readFileSync, writeFileSync, existsSync, rmSync, openSync, readSync, fstatSync } from 'node:fs';
import { gzipSync } from 'node:zlib';

const variant = process.argv[2];
const src = new URL('../build/br-out/images/', import.meta.url);
const dst = new URL('../web/images/', import.meta.url);
mkdirSync(dst, { recursive: true });
const manifestFile = new URL('manifest.json', dst);
const m = existsSync(manifestFile) ? JSON.parse(readFileSync(manifestFile)) : { profiles: {} };
m.sizes ??= {};
const put = (name, data) => {
  writeFileSync(new URL(name, dst), data);
  m.sizes[name] = data.length;
  console.log(`${name}: ${data.length}`);
  return name;
};
const gz = (b) => gzipSync(b, { level: 9 });

m.firmware = put('fw_jump.bin.gz', gz(readFileSync(new URL('fw_jump.bin', src))));
m.kernel = put('Image.gz', gz(readFileSync(new URL('Image', src))));

if (variant === 'base') {
  put('rootfs.cpio.gz', readFileSync(new URL('rootfs.cpio.gz', src)));
  m.default ??= 'shell';
  m.profiles.shell = {
    title: '셸 (메모리에서 실행)', ramMB: 128, initrd: 'rootfs.cpio.gz', args: 'console=ttyS0',
  };
} else if (variant === 'desktop') {
  const CHUNK = 128 * 1024;
  const fd = openSync(new URL('rootfs.ext4', src));
  const size = fstatSync(fd).size;
  const dir = 'disk';
  rmSync(new URL(dir, dst), { recursive: true, force: true });
  mkdirSync(new URL(dir, dst));
  const buf = Buffer.alloc(CHUNK);
  const empty = [];
  let total = 0, count = 0;
  for (let i = 0; i * CHUNK < size; i++) {
    const n = readSync(fd, buf, 0, CHUNK, i * CHUNK);
    const b = buf.subarray(0, n);
    if (b.every((x) => x === 0)) { empty.push(i); continue; }
    const z = gz(b);
    writeFileSync(new URL(`${dir}/${i}.gz`, dst), z);
    total += z.length;
    count++;
  }
  console.log(`disk: ${size} bytes, ${count} chunks, ${total} bytes compressed`);
  m.default = 'desktop';
  const old = m.profiles.desktop?.disk ?? {};
  m.profiles.desktop = {
    title: '데스크톱', ramMB: 256,
    args: 'console=ttyS0 root=/dev/vda rw',
    disk: { size, chunk: CHUNK, dir, empty, preload: (old.preload ?? []).filter((i) => !empty.includes(i) && i * CHUNK < size) },
  };
} else {
  console.error('usage: pack-images.mjs base|desktop');
  process.exit(2);
}
writeFileSync(manifestFile, JSON.stringify(m) + '\n');
