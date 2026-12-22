// Unit tests for the terminal model (no browser needed).
import assert from 'node:assert/strict';
import { Screen, charWidth } from '../web/terminal.js';

let n = 0;
const t = (name, fn) => {
  fn();
  n++;
  console.log('ok  ', name);
};
const S = (c = 10, r = 4, o) => new Screen(c, r, o);

t('text, CR LF, wrap', () => {
  const s = S();
  s.write('hello\r\nworld12345x');
  assert.equal(s.toString(), 'hello\nworld12345\nx');
});
t('wrap is deferred until the next character', () => {
  const s = S();
  s.write('1234567890\r\nab');
  assert.equal(s.toString(), '1234567890\nab');
});
t('scrolls into the history', () => {
  const s = S();
  s.write('1\r\n2\r\n3\r\n4\r\n5');
  assert.equal(s.toString(), '2\n3\n4\n5');
  assert.equal(s.history.length, 1);
});
t('cursor addressing and erase', () => {
  const s = S();
  s.write('aaaa\r\nbbbb\x1b[1;2HX\x1b[K\x1b[2;3H\x1b[1K');
  assert.equal(s.toString(), 'aX\n   b');
});
t('colours', () => {
  const s = S();
  s.write('\x1b[1;31mR\x1b[38;5;200mP\x1b[48;2;1;2;3mT\x1b[0mN');
  const [r, p, q, z] = s.lines[0];
  assert.deepEqual([r.fg, r.attr, p.fg, q.bg, z.fg, z.bg, z.attr], [1, 1, 200, 0x1010203, -1, -1, 0]);
});
t('scroll region, insert and delete line', () => {
  const s = S();
  s.write('1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[2;1H\x1b[L');
  assert.equal(s.toString(), '1\n\n2\n4');
  s.write('\x1b[M');
  assert.equal(s.toString(), '1\n2\n\n4');
});
t('alternate screen restores the old one', () => {
  const s = S();
  s.write('shell\x1b[?1049h\x1b[Hvi\x1b[?1049l$');
  assert.equal(s.toString(), 'shell$');
});
t('answers a cursor position query', () => {
  let r = '';
  const s = S(80, 24, { reply: (x) => { r += x; } });
  s.write('\x1b[999;999H\x1b[6n');
  assert.equal(r, '\x1b[24;80R');
});
t('wide characters', () => {
  assert.equal(charWidth('한'.codePointAt(0)), 2);
  const s = S(5, 2);
  s.write('한글가');
  assert.equal(s.toString(), '한글\n가');
});
t('insert and delete characters', () => {
  const s = S();
  s.write('abcdef\x1b[1;2H\x1b[2@\x1b[1;5H\x1b[P');
  assert.equal(s.toString(), 'a  bdef');
});
t('line drawing and titles', () => {
  const s = S();
  let title;
  s.onTitle = (x) => { title = x; };
  s.write('\x1b(0lqk\x1b(B\x1b]0;hi\x07ok');
  assert.equal(s.toString(), '┌─┐ok');
  assert.equal(title, 'hi');
});
t('survives random input', () => {
  const s = S(20, 6);
  let seed = 1;
  const rnd = (k) => (seed = (seed * 48271) % 2147483647) % k;
  const parts = ['\x1b', '[', ';', '?', '9', '1', '0', 'H', 'J', 'K', 'L', 'M', 'P', '@', 'r', 'm', 'h', 'l', 'S', 'T', 'X', '\n', '\r', 'a', '한', '\t', '\b', '7', '8', 'c', ']', '\x07'];
  for (let i = 0; i < 200000; i++) {
    s.write(parts[rnd(parts.length)]);
    if (i % 5000 === 0) s.resize(5 + rnd(60), 2 + rnd(30));
    assert.ok(s.lines.length === s.rows && s.lines[s.y].length === s.cols && s.x < s.cols && s.x >= 0);
  }
});
console.log(`terminal: ${n} tests passed`);
