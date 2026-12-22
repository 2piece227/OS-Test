// A VT100/xterm-style terminal. `Screen` is the model (parser and character
// grid) and touches no DOM, so it can be tested in Node. `TerminalView` draws
// it and turns key presses into bytes.

const DEFAULT = -1;
const A = { BOLD: 1, DIM: 2, ITALIC: 4, UNDER: 8, INVERSE: 16, HIDDEN: 32, STRIKE: 64 };
const LINE_DRAWING = {
  '`': '◆', a: '▒', f: '°', g: '±', j: '┘', k: '┐', l: '┌', m: '└', n: '┼', o: '⎺', p: '⎻', q: '─',
  r: '⎼', s: '⎽', t: '├', u: '┤', v: '┴', w: '┬', x: '│', y: '≤', z: '≥', '~': '·',
};

/** Columns a character occupies: 0 for combining marks, 2 for CJK and emoji. */
export function charWidth(cp) {
  if (cp < 0x300) return 1;
  if (cp <= 0x36f || (cp >= 0x200b && cp <= 0x200f) || (cp >= 0xfe00 && cp <= 0xfe0f)) return 0;
  return (cp >= 0x1100 && cp <= 0x115f) || (cp >= 0x2e80 && cp <= 0x303e) || (cp >= 0x3041 && cp <= 0xa4cf)
    || (cp >= 0xac00 && cp <= 0xd7a3) || (cp >= 0xf900 && cp <= 0xfaff) || (cp >= 0xfe30 && cp <= 0xfe6f)
    || (cp >= 0xff00 && cp <= 0xff60) || (cp >= 0xffe0 && cp <= 0xffe6) || (cp >= 0x1f300 && cp <= 0x1faff)
    || (cp >= 0x20000 && cp <= 0x3fffd) ? 2 : 1;
}

export class Screen {
  constructor(cols = 80, rows = 24, { scrollback = 3000, reply = () => {} } = {}) {
    this.cols = cols;
    this.rows = rows;
    this.maxHistory = scrollback;
    this.reply = reply;
    this.onTitle = () => {};
    this.onBell = () => {};
    this.reset();
  }

  reset() {
    this.history = [];
    this.pen = { fg: DEFAULT, bg: DEFAULT, attr: 0 };
    this.lines = this.blankScreen();
    this.alt = null;
    this.x = this.y = 0;
    this.top = 0;
    this.bottom = this.rows - 1;
    this.wrapPending = false;
    this.modes = { autowrap: true, insert: false, origin: false, cursor: true, appCursor: false, paste: false };
    this.charsets = ['B', 'B'];
    this.shift = 0;
    this.saved = null;
    this.tabs = new Set();
    for (let i = 0; i < 1000; i += 8) this.tabs.add(i);
    this.state = 'ground';
    this.lastChar = ' ';
  }

  blankCell() {
    return { ch: ' ', fg: DEFAULT, bg: this.pen.bg, attr: 0 };
  }
  blankLine() {
    return Array.from({ length: this.cols }, () => this.blankCell());
  }
  blankScreen() {
    return Array.from({ length: this.rows }, () => this.blankLine());
  }

  resize(cols, rows) {
    if (cols === this.cols && rows === this.rows) return;
    const fit = (lines) => {
      for (const l of lines) {
        while (l.length < cols) l.push({ ch: ' ', fg: DEFAULT, bg: DEFAULT, attr: 0 });
        l.length = cols;
      }
    };
    this.cols = cols;
    // Shrinking pushes lines into the history, growing pulls them back.
    while (this.lines.length > rows) {
      if (this.y < this.lines.length - 1 && this.lines.at(-1).every((c) => c.ch === ' ')) this.lines.pop();
      else {
        const l = this.lines.shift();
        if (!this.alt) this.history.push(l);
        this.y = Math.max(0, this.y - 1);
      }
    }
    this.rows = rows;
    while (this.lines.length < rows) {
      if (!this.alt && this.history.length) {
        this.lines.unshift(this.history.pop());
        this.y++;
      } else this.lines.push(this.blankLine());
    }
    fit(this.lines);
    if (this.alt) {
      while (this.alt.lines.length > rows) this.alt.lines.shift();
      while (this.alt.lines.length < rows) this.alt.lines.push(this.blankLine());
      fit(this.alt.lines);
    }
    this.top = 0;
    this.bottom = rows - 1;
    this.x = Math.min(this.x, cols - 1);
    this.y = Math.min(this.y, rows - 1);
    this.wrapPending = false;
  }

  write(text) {
    for (const ch of text) this.put(ch);
  }

  put(ch) {
    const c = ch.codePointAt(0);
    switch (this.state) {
      case 'ground':
        if (c < 0x20 || c === 0x7f) this.control(c);
        else this.print(ch, c);
        return;
      case 'esc': return this.escape(ch, c);
      case 'csi':
        if (c < 0x20) this.control(c);
        else if (c >= 0x40 && c <= 0x7e) {
          this.state = 'ground';
          this.csi(ch);
        } else this.seq += ch;
        return;
      case 'charset':
        this.charsets[this.charsetSlot] = ch;
        this.state = 'ground';
        return;
      case 'hash':
        if (ch === '8') this.lines.forEach((l) => l.forEach((cell) => { cell.ch = 'E'; }));
        this.state = 'ground';
        return;
      case 'osc':
        if (c === 7 || c === 0x9c) this.osc();
        else if (c === 0x1b) this.state = 'osc-esc';
        else if (this.seq.length < 4096) this.seq += ch;
        return;
      case 'osc-esc':
        this.osc();
        if (ch !== '\\') { this.state = 'esc'; this.escape(ch, c); }
        return;
      case 'string': // DCS, APC, PM: swallow up to ST
        if (c === 0x1b) this.state = 'string-esc';
        else if (c === 7) this.state = 'ground';
        return;
      case 'string-esc':
        this.state = ch === '\\' ? 'ground' : 'string';
    }
  }

  control(c) {
    switch (c) {
      case 7: this.onBell(); break;
      case 8: this.x = Math.max(0, this.x - 1); this.wrapPending = false; break;
      case 9: this.tab(1); break;
      case 10: case 11: case 12: this.lineFeed(); break;
      case 13: this.x = 0; this.wrapPending = false; break;
      case 14: this.shift = 1; break;
      case 15: this.shift = 0; break;
      case 0x18: case 0x1a: this.state = 'ground'; break;
      case 0x1b: this.state = 'esc'; break;
    }
  }

  tab(n) {
    for (; n > 0; n--) {
      do this.x++; while (this.x < this.cols - 1 && !this.tabs.has(this.x));
      this.x = Math.min(this.x, this.cols - 1);
    }
    for (; n < 0; n++) {
      do this.x--; while (this.x > 0 && !this.tabs.has(this.x));
      this.x = Math.max(this.x, 0);
    }
  }

  print(ch, c) {
    const w = charWidth(c);
    if (w === 0) {
      const p = this.lines[this.y][Math.max(0, this.x - (this.wrapPending ? 0 : 1))];
      if (p.ch) p.ch += ch;
      return;
    }
    if (this.charsets[this.shift] === '0' && LINE_DRAWING[ch]) ch = LINE_DRAWING[ch];
    if (this.wrapPending || (w === 2 && this.x === this.cols - 1)) {
      if (this.modes.autowrap) {
        this.x = 0;
        this.lineFeed();
      } else this.x = this.cols - w;
      this.wrapPending = false;
    }
    const line = this.lines[this.y];
    if (this.modes.insert) {
      for (let i = 0; i < w; i++) line.splice(this.x, 0, this.blankCell());
      line.length = this.cols;
    }
    // overwriting half of a wide character erases the other half
    if (line[this.x].ch === '' && this.x > 0) line[this.x - 1].ch = ' ';
    if (line[this.x + w]?.ch === '') line[this.x + w].ch = ' ';
    const { fg, bg, attr } = this.pen;
    line[this.x] = { ch, fg, bg, attr };
    if (w === 2) line[this.x + 1] = { ch: '', fg, bg, attr };
    this.lastChar = ch;
    this.x += w;
    if (this.x >= this.cols) {
      this.x = this.cols - 1;
      this.wrapPending = true;
    }
  }

  lineFeed() {
    this.wrapPending = false;
    if (this.y === this.bottom) this.scrollUp(1);
    else if (this.y < this.rows - 1) this.y++;
  }
  scrollUp(n) {
    for (n = Math.min(n, this.bottom - this.top + 1); n > 0; n--) {
      const [l] = this.lines.splice(this.top, 1);
      if (this.top === 0 && !this.alt) {
        this.history.push(l);
        if (this.history.length > this.maxHistory) this.history.shift();
      }
      this.lines.splice(this.bottom, 0, this.blankLine());
    }
  }
  scrollDown(n) {
    for (n = Math.min(n, this.bottom - this.top + 1); n > 0; n--) {
      this.lines.splice(this.bottom, 1);
      this.lines.splice(this.top, 0, this.blankLine());
    }
  }

  escape(ch, c) {
    this.state = 'ground';
    switch (ch) {
      case '[': this.state = 'csi'; this.seq = ''; break;
      case ']': this.state = 'osc'; this.seq = ''; break;
      case 'P': case '_': case '^': case 'X': this.state = 'string'; break;
      case '(': case ')': this.state = 'charset'; this.charsetSlot = ch === '(' ? 0 : 1; break;
      case '*': case '+': this.state = 'charset'; this.charsetSlot = 2; break;
      case '#': this.state = 'hash'; break;
      case '7': this.save(); break;
      case '8': this.restore(); break;
      case 'D': this.lineFeed(); break;
      case 'E': this.x = 0; this.lineFeed(); break;
      case 'H': this.tabs.add(this.x); break;
      case 'M':
        this.wrapPending = false;
        if (this.y === this.top) this.scrollDown(1);
        else if (this.y > 0) this.y--;
        break;
      case 'c': this.reset(); break;
      default: if (c < 0x20) this.control(c);
    }
  }
  save() {
    this.saved = { x: this.x, y: this.y, pen: { ...this.pen }, charsets: [...this.charsets], shift: this.shift };
  }
  restore() {
    const s = this.saved ?? { x: 0, y: 0, pen: { fg: DEFAULT, bg: DEFAULT, attr: 0 }, charsets: ['B', 'B'], shift: 0 };
    this.x = Math.min(s.x, this.cols - 1);
    this.y = Math.min(s.y, this.rows - 1);
    this.pen = { ...s.pen };
    this.charsets = [...s.charsets];
    this.shift = s.shift;
    this.wrapPending = false;
  }
  osc() {
    this.state = 'ground';
    const m = /^[02];(.*)$/s.exec(this.seq);
    if (m) this.onTitle(m[1]);
  }

  moveTo(x, y) {
    const [lo, hi] = this.modes.origin ? [this.top, this.bottom] : [0, this.rows - 1];
    this.x = Math.max(0, Math.min(this.cols - 1, x));
    this.y = Math.max(lo, Math.min(hi, y + (this.modes.origin ? this.top : 0)));
    this.wrapPending = false;
  }
  erase(y, from, to) {
    const l = this.lines[y];
    for (let i = from; i < to; i++) l[i] = this.blankCell();
  }

  csi(final) {
    const m = /^([?>=!]?)([\d;:]*)(.*)$/s.exec(this.seq);
    const [, prefix, list, inter] = m;
    const p = list.replaceAll(':', ';').split(';').map((s) => (s === '' ? NaN : Math.min(Number(s), 65535)));
    const n = (i, d) => (Number.isNaN(p[i] ?? NaN) ? d : p[i]);
    const n1 = Math.max(1, n(0, 1));
    if (prefix === '?' && (final === 'h' || final === 'l')) {
      for (const v of p) this.privateMode(v, final === 'h');
      return;
    }
    if (prefix === '>' && final === 'c') return this.reply('\x1b[>0;1;0c');
    if (prefix === '!' && final === 'p') return this.softReset();
    if (prefix || inter) return;
    const { x, y, cols, rows } = this;
    switch (final) {
      case '@':
        for (let i = 0; i < Math.min(n1, cols); i++) this.lines[y].splice(x, 0, this.blankCell());
        this.lines[y].length = cols;
        break;
      case 'A': this.y = Math.max(y >= this.top ? this.top : 0, y - n1); this.wrapPending = false; break;
      case 'B': case 'e': this.y = Math.min(y <= this.bottom ? this.bottom : rows - 1, y + n1); this.wrapPending = false; break;
      case 'C': case 'a': this.x = Math.min(cols - 1, x + n1); this.wrapPending = false; break;
      case 'D': this.x = Math.max(0, x - n1); this.wrapPending = false; break;
      case 'E': this.x = 0; this.y = Math.min(this.bottom, y + n1); this.wrapPending = false; break;
      case 'F': this.x = 0; this.y = Math.max(this.top, y - n1); this.wrapPending = false; break;
      case 'G': case '`': this.x = Math.min(cols, n1) - 1; this.wrapPending = false; break;
      case 'H': case 'f': this.moveTo(Math.max(1, n(1, 1)) - 1, n1 - 1); break;
      case 'I': this.tab(n1); break;
      case 'Z': this.tab(-n1); break;
      case 'J': {
        const k = n(0, 0);
        if (k === 0) { this.erase(y, x, cols); for (let i = y + 1; i < rows; i++) this.erase(i, 0, cols); }
        else if (k === 1) { this.erase(y, 0, x + 1); for (let i = 0; i < y; i++) this.erase(i, 0, cols); }
        else if (k === 2) for (let i = 0; i < rows; i++) this.erase(i, 0, cols);
        else if (k === 3) this.history = [];
        break;
      }
      case 'K': {
        const k = n(0, 0);
        this.erase(y, k === 0 ? x : 0, k === 1 ? x + 1 : cols);
        break;
      }
      case 'L': case 'M':
        if (y >= this.top && y <= this.bottom) {
          for (let i = 0; i < Math.min(n1, this.bottom - y + 1); i++) {
            this.lines.splice(final === 'L' ? this.bottom : y, 1);
            this.lines.splice(final === 'L' ? y : this.bottom, 0, this.blankLine());
          }
          this.x = 0;
        }
        break;
      case 'P':
        this.lines[y].splice(x, Math.min(n1, cols - x));
        while (this.lines[y].length < cols) this.lines[y].push(this.blankCell());
        break;
      case 'S': this.scrollUp(n1); break;
      case 'T': this.scrollDown(n1); break;
      case 'X': this.erase(y, x, Math.min(cols, x + n1)); break;
      case 'b': for (let i = 0; i < Math.min(n1, cols * rows); i++) this.print(this.lastChar, this.lastChar.codePointAt(0)); break;
      case 'c': this.reply('\x1b[?62;22c'); break;
      case 'd': this.moveTo(x, n1 - 1); break;
      case 'g': if (n(0, 0) === 3) this.tabs.clear(); else this.tabs.delete(x); break;
      case 'h': case 'l': if (p.includes(4)) this.modes.insert = final === 'h'; break;
      case 'm': this.sgr(p); break;
      case 'n':
        if (n(0, 0) === 5) this.reply('\x1b[0n');
        else if (n(0, 0) === 6) this.reply(`\x1b[${y + 1 - (this.modes.origin ? this.top : 0)};${x + 1}R`);
        break;
      case 'r': {
        const t = n1 - 1, b = Math.min(rows, n(1, rows) || rows) - 1;
        if (t < b) { this.top = t; this.bottom = b; this.moveTo(0, 0); }
        break;
      }
      case 's': this.save(); break;
      case 'u': this.restore(); break;
      case 't': if (n(0, 0) === 18) this.reply(`\x1b[8;${rows};${cols}t`); break;
    }
  }
  softReset() {
    Object.assign(this.modes, { autowrap: true, insert: false, origin: false, cursor: true, appCursor: false });
    this.top = 0;
    this.bottom = this.rows - 1;
    this.pen = { fg: DEFAULT, bg: DEFAULT, attr: 0 };
    this.charsets = ['B', 'B'];
    this.shift = 0;
  }
  privateMode(v, on) {
    switch (v) {
      case 1: this.modes.appCursor = on; break;
      case 6: this.modes.origin = on; this.moveTo(0, 0); break;
      case 7: this.modes.autowrap = on; break;
      case 25: this.modes.cursor = on; break;
      case 2004: this.modes.paste = on; break;
      case 1048: if (on) this.save(); else this.restore(); break;
      case 47: case 1047: case 1049:
        if (on && !this.alt) {
          if (v === 1049) this.save();
          this.alt = { lines: this.lines };
          this.lines = this.blankScreen();
        } else if (!on && this.alt) {
          this.lines = this.alt.lines;
          this.alt = null;
          if (v === 1049) this.restore();
        }
        break;
    }
  }
  sgr(p) {
    const pen = this.pen;
    for (let i = 0; i < p.length; i++) {
      const v = Number.isNaN(p[i]) ? 0 : p[i];
      const on = (a) => { pen.attr |= a; };
      const off = (a) => { pen.attr &= ~a; };
      if (v === 0) { pen.fg = pen.bg = DEFAULT; pen.attr = 0; }
      else if (v === 1) on(A.BOLD);
      else if (v === 2) on(A.DIM);
      else if (v === 3) on(A.ITALIC);
      else if (v === 4) on(A.UNDER);
      else if (v === 7) on(A.INVERSE);
      else if (v === 8) on(A.HIDDEN);
      else if (v === 9) on(A.STRIKE);
      else if (v === 22) off(A.BOLD | A.DIM);
      else if (v === 23) off(A.ITALIC);
      else if (v === 24) off(A.UNDER);
      else if (v === 27) off(A.INVERSE);
      else if (v === 28) off(A.HIDDEN);
      else if (v === 29) off(A.STRIKE);
      else if (v >= 30 && v <= 37) pen.fg = v - 30;
      else if (v === 39) pen.fg = DEFAULT;
      else if (v >= 40 && v <= 47) pen.bg = v - 40;
      else if (v === 49) pen.bg = DEFAULT;
      else if (v >= 90 && v <= 97) pen.fg = v - 82;
      else if (v >= 100 && v <= 107) pen.bg = v - 92;
      else if (v === 38 || v === 48) {
        let c = null;
        if (p[i + 1] === 5) { c = p[i + 2] & 255; i += 2; }
        else if (p[i + 1] === 2) {
          c = 0x1000000 | (p[i + 2] & 255) << 16 | (p[i + 3] & 255) << 8 | (p[i + 4] & 255);
          i += 4;
        }
        if (c !== null) pen[v === 38 ? 'fg' : 'bg'] = c;
      }
    }
  }

  text(y) {
    return this.lines[y].map((c) => c.ch).join('').trimEnd();
  }
  toString() {
    return this.lines.map((_, y) => this.text(y)).join('\n').trimEnd();
  }
}

// ------------------------------------------------------------------- view

function color(c) {
  if (c < 16) return `var(--ansi-${c})`;
  if (c >= 0x1000000) return '#' + (c & 0xffffff).toString(16).padStart(6, '0');
  if (c >= 232) { const g = 8 + (c - 232) * 10; return `rgb(${g},${g},${g})`; }
  const v = (n) => (n ? 55 + n * 40 : 0);
  c -= 16;
  return `rgb(${v(Math.floor(c / 36))},${v(Math.floor(c / 6) % 6)},${v(c % 6)})`;
}

function cellStyle(c) {
  let { fg, bg } = c;
  if (c.attr & A.BOLD && fg >= 0 && fg < 8) fg += 8;
  let f = fg === DEFAULT ? 'var(--term-fg)' : color(fg);
  let b = bg === DEFAULT ? '' : color(bg);
  if (c.attr & A.INVERSE) [f, b] = [b || 'var(--term-bg)', f];
  if (c.attr & A.HIDDEN) f = 'transparent';
  let s = `color:${f};`;
  if (b) s += `background:${b};`;
  if (c.attr & A.BOLD) s += 'font-weight:700;';
  if (c.attr & A.DIM) s += 'opacity:.65;';
  if (c.attr & A.ITALIC) s += 'font-style:italic;';
  if (c.attr & (A.UNDER | A.STRIKE)) {
    s += `text-decoration:${c.attr & A.UNDER ? 'underline ' : ''}${c.attr & A.STRIKE ? 'line-through' : ''};`;
  }
  return s;
}

const SPECIAL = {
  Enter: '\r', Backspace: '\x7f', Tab: '\t', Escape: '\x1b', Insert: '\x1b[2~', Delete: '\x1b[3~',
  PageUp: '\x1b[5~', PageDown: '\x1b[6~', F1: '\x1bOP', F2: '\x1bOQ', F3: '\x1bOR', F4: '\x1bOS',
  F5: '\x1b[15~', F6: '\x1b[17~', F7: '\x1b[18~', F8: '\x1b[19~', F9: '\x1b[20~', F10: '\x1b[21~',
  F11: '\x1b[23~', F12: '\x1b[24~',
};
const CURSOR = { ArrowUp: 'A', ArrowDown: 'B', ArrowRight: 'C', ArrowLeft: 'D', Home: 'H', End: 'F' };

export class TerminalView {
  /** `send(text)` receives what the user types. */
  constructor(root, send) {
    this.root = root;
    this.send = send;
    this.screen = new Screen(80, 24, { reply: send });
    this.linesEl = document.createElement('div');
    this.linesEl.className = 'term-lines';
    this.input = document.createElement('textarea');
    this.input.className = 'term-input';
    this.input.setAttribute('aria-label', '터미널 입력');
    for (const a of ['autocapitalize', 'autocomplete', 'autocorrect']) this.input.setAttribute(a, 'off');
    this.input.spellcheck = false;
    root.append(this.linesEl, this.input);
    this.rowEls = [];
    this.drawn = [];
    this.queued = false;
    this.focused = false;

    this.input.addEventListener('keydown', (e) => this.onKey(e));
    this.input.addEventListener('input', () => {
      if (this.composing) return;
      if (this.input.value) this.send(this.input.value);
      this.input.value = '';
    });
    this.input.addEventListener('compositionstart', () => { this.composing = true; });
    this.input.addEventListener('compositionend', () => {
      this.composing = false;
      if (this.input.value) this.send(this.input.value);
      this.input.value = '';
    });
    this.input.addEventListener('paste', (e) => {
      e.preventDefault();
      const t = e.clipboardData.getData('text').replaceAll('\r\n', '\r').replaceAll('\n', '\r');
      this.send(this.screen.modes.paste ? `\x1b[200~${t}\x1b[201~` : t);
    });
    this.input.addEventListener('focus', () => { this.focused = true; this.schedule(); });
    this.input.addEventListener('blur', () => { this.focused = false; this.schedule(); });
    root.addEventListener('mouseup', () => {
      if (getSelection().isCollapsed) this.focus();
    });
    new ResizeObserver(() => this.fit()).observe(root);
  }

  focus() {
    this.input.focus({ preventScroll: true });
  }
  write(text) {
    this.screen.write(text);
    this.schedule();
  }
  reset() {
    this.screen.reset();
    this.schedule();
  }

  onKey(e) {
    if (this.composing || e.isComposing) return;
    let s = null;
    const mod = 1 + (e.shiftKey ? 1 : 0) + (e.altKey ? 2 : 0) + (e.ctrlKey ? 4 : 0);
    if (CURSOR[e.key]) {
      const c = CURSOR[e.key];
      s = mod > 1 ? `\x1b[1;${mod}${c}` : (this.screen.modes.appCursor ? '\x1bO' : '\x1b[') + c;
    } else if (e.key === 'Tab' && e.shiftKey) s = '\x1b[Z';
    else if (SPECIAL[e.key]) {
      // PageUp and PageDown with shift scroll the view instead
      if (e.shiftKey && e.key.startsWith('Page')) return;
      s = SPECIAL[e.key];
      if (e.altKey) s = '\x1b' + s;
    } else if (e.ctrlKey && !e.metaKey && e.key.length === 1) {
      const c = e.key.toUpperCase().charCodeAt(0);
      if (e.shiftKey && (c === 67 || c === 86)) return; // copy and paste
      if (c === 67 && !getSelection().isCollapsed) return;
      if (c === 86) return;
      if (c >= 64 && c < 96) s = String.fromCharCode(c & 31);
      else if (e.key === ' ') s = '\0';
      else if (e.key === '/') s = '\x1f';
    } else if (e.altKey && !e.metaKey && e.key.length === 1 && e.key.charCodeAt(0) < 128) s = '\x1b' + e.key;
    if (s !== null) {
      e.preventDefault();
      this.send(s);
      this.scrollToEnd();
    }
  }

  /** Chooses the number of columns and rows that fit the element. */
  fit() {
    if (!this.root.clientWidth || !this.root.clientHeight) return;
    const probe = document.createElement('span');
    probe.textContent = 'M'.repeat(100);
    probe.className = 'term-probe';
    this.linesEl.append(probe);
    const r = probe.getBoundingClientRect();
    probe.remove();
    if (!r.width) return;
    this.cellW = r.width / 100;
    this.cellH = r.height;
    const st = getComputedStyle(this.linesEl);
    const w = this.linesEl.clientWidth - parseFloat(st.paddingLeft) - parseFloat(st.paddingRight);
    const h = this.root.clientHeight - parseFloat(st.paddingTop) - parseFloat(st.paddingBottom);
    const cols = Math.max(20, Math.floor(w / this.cellW));
    const rows = Math.max(6, Math.floor(h / this.cellH));
    this.screen.resize(cols, rows);
    this.schedule();
  }

  atEnd() {
    return this.root.scrollHeight - this.root.scrollTop - this.root.clientHeight < 30;
  }
  scrollToEnd() {
    this.root.scrollTop = this.root.scrollHeight;
  }

  schedule() {
    if (this.queued) return;
    this.queued = true;
    requestAnimationFrame(() => {
      this.queued = false;
      this.draw();
    });
  }

  draw() {
    const s = this.screen;
    const stick = this.atEnd();
    const all = s.history.length + s.rows;
    while (this.rowEls.length < all) {
      const el = document.createElement('div');
      el.className = 'term-row';
      this.linesEl.append(el);
      this.rowEls.push(el);
      this.drawn.push(null);
    }
    while (this.rowEls.length > all) {
      this.rowEls.pop().remove();
      this.drawn.pop();
    }
    for (let i = 0; i < all; i++) {
      const line = i < s.history.length ? s.history[i] : s.lines[i - s.history.length];
      // history lines never change; screen lines are compared by markup
      if (i < s.history.length && this.drawn[i] === line) continue;
      const cur = s.modes.cursor && i === s.history.length + s.y ? s.x : -1;
      const html = this.rowHtml(line, cur);
      if (this.rowEls[i].dataset.h !== html) {
        this.rowEls[i].innerHTML = html;
        this.rowEls[i].dataset.h = html;
      }
      if (i < s.history.length) {
        this.drawn[i] = line;
        delete this.rowEls[i].dataset.h;
      } else this.drawn[i] = null;
    }
    if (stick) this.scrollToEnd();
  }

  rowHtml(line, cursor) {
    const esc = (t) => t.replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
    let end = line.length;
    while (end > 0 && line[end - 1].ch === ' ' && line[end - 1].bg === DEFAULT && !line[end - 1].attr && end - 1 !== cursor) end--;
    let html = '', run = '', style = null;
    const flush = () => {
      if (run) html += style === 'color:var(--term-fg);' ? esc(run) : `<span style="${style}">${esc(run)}</span>`;
      run = '';
    };
    for (let i = 0; i < end; i++) {
      const c = line[i];
      if (c.ch === '') continue;
      const st = cellStyle(c);
      if (i === cursor) {
        flush();
        html += `<span class="term-cursor${this.focused ? ' on' : ''}" style="${st}">${esc(c.ch)}</span>`;
        continue;
      }
      if (charWidth(c.ch.codePointAt(0)) === 2) {
        flush();
        html += `<span class="term-wide" style="${st}">${esc(c.ch)}</span>`;
        continue;
      }
      if (st !== style) { flush(); style = st; }
      run += c.ch;
    }
    flush();
    return html || ' ';
  }
}
