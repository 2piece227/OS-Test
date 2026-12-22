/** Decodes hex of struct input_event (24 bytes each) to "type code value;"... */
export function decodeEvents(hex) {
  const b = Buffer.from(hex.replace(/\s/g, ''), 'hex');
  let out = '';
  for (let o = 0; o + 24 <= b.length; o += 24) {
    out += `${b.readUInt16LE(o + 16)} ${b.readUInt16LE(o + 18)} ${b.readInt32LE(o + 20)};`;
  }
  return out;
}

/**
 * Guest command that fills the 1024x768 screen with 48 copies of 64 KB of
 * random data and prints that block, so the test knows every pixel.
 * The writes are larger than one line on purpose: Linux 6.18 does not refresh
 * the screen for writes of exactly one 4096-byte line (same under QEMU).
 */
export const FILL_SCREEN = `printf '\\033[?25l' > /dev/tty1; echo 0 > /sys/class/graphics/fbcon/cursor_blink; \
head -c 65536 /dev/urandom > /tmp/b; dd if=/tmp/b of=/dev/fb0 bs=65536 2>/dev/null; for i in $(seq 47); do dd if=/tmp/b of=/dev/fb0 bs=65536 seek=$i 2>/dev/null; done; sleep 1; hexdump -v -e '1/1 "%02x"' /tmp/b`;

/** Compares 0xBBGGRR pixels with the block; returns the number of differences. */
export function screenDifferences(px, hex) {
  const b = Buffer.from(hex.replace(/\s/g, ''), 'hex');
  if (b.length !== 65536 || px.length !== 1024 * 768) throw new Error(`sizes ${b.length}, ${px.length}`);
  let bad = 0;
  for (let i = 0; i < px.length; i++) {
    const o = (i * 4) % 65536; // the guest stores blue, green, red, unused
    if ((px[i] & 0xffffff) !== (b[o] << 16 | b[o + 1] << 8 | b[o + 2])) bad++;
  }
  return bad;
}
