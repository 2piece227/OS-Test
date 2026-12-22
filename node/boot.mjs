// Boots a profile in Node with this terminal attached to the serial port.
// usage: node node/boot.mjs [profile]     (quit with Ctrl-A x)
import { bootProfile, EXIT } from './machine.mjs';

const m = await bootProfile(process.argv[2] ?? 'shell');
let quit = false, prefix = false, wake = null;
if (process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.on('data', (d) => {
  for (const b of d) {
    if (prefix) { prefix = false; if (b === 0x78) quit = true; else m.x.uart_put(b); }
    else if (b === 1) prefix = true;
    else m.x.uart_put(b);
  }
  wake?.();
});
for (;;) {
  const code = m.x.run(2_000_000);
  const out = m.uartOutBytes();
  if (out) process.stdout.write(out);
  m.pumpDisk(() => wake?.());
  if (quit || code >= EXIT.POWEROFF) break;
  if (code === EXIT.IDLE) {
    await new Promise((r) => { wake = r; setTimeout(r, Math.min(m.x.idle_ms(), 1000)); });
    wake = null;
  } else await new Promise((r) => setImmediate(r));
}
if (process.stdin.isTTY) process.stdin.setRawMode(false);
process.exit(0);
