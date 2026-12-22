import { TerminalView } from './terminal.js';
import { KEYCODES, BUTTONS } from './keycodes.js';

const $ = (id) => document.getElementById(id);
const params = new URLSearchParams(location.search);

/** Boot milestones, recognised in the serial output of the guest itself. */
const STEPS = {
  shell: [['펌웨어', /OpenSBI v/], ['커널', /Linux version/], ['사용자 공간', /Run \/(sbin\/)?init/], ['로그인', /login:/]],
  desktop: [['펌웨어', /OpenSBI v/], ['커널', /Linux version/], ['사용자 공간', /Run \/(sbin\/)?init/], ['데스크톱', /rvweb: desktop ready/]],
};

let worker = null;
let canvas = null;
let t0 = 0;
let steps = [];
let tail = '';
const held = new Set();
const decoder = new TextDecoder();

const term = new TerminalView($('terminal'), (text) => post({ t: 'uart', text }));
const post = (m) => worker?.postMessage(m);

// Kept on window so that tests and curious people can look inside.
const api = { term, steps: {}, stats: null, state: 'off', serial: '', get canvas() { return canvas; }, post };
window.rvweb = api;

function setState(state, text) {
  api.state = state;
  $('led').dataset.state = state;
  $('state').textContent = text;
  const on = state === 'on' || state === 'loading';
  $('power').textContent = on ? '전원 끄기' : '전원 켜기';
  $('restart').disabled = !on;
}
function notice(text) {
  $('notice').textContent = text;
}

function show(view) {
  for (const v of ['screen', 'serial']) {
    $('view-' + v).hidden = v !== view;
    $('tab-' + v).setAttribute('aria-selected', v === view);
  }
  if (view === 'serial') { term.fit(); term.focus(); } else { layout(); canvas?.focus(); }
}

function drawSteps() {
  $('steps').replaceChildren(...steps.map((s) => {
    const li = document.createElement('li');
    li.textContent = s.name;
    if (s.at !== null) {
      li.className = 'done';
      const b = document.createElement('b');
      b.textContent = (s.at / 1000).toFixed(1) + '초';
      li.append(b);
    }
    return li;
  }));
}

function onSerial(text) {
  term.write(text);
  api.serial += text;
  if (api.serial.length > 400000) api.serial = api.serial.slice(-300000);
  tail += text;
  let changed = false;
  for (const s of steps) {
    if (s.at === null && s.re.test(tail)) {
      s.at = performance.now() - t0;
      api.steps[s.name] = s.at;
      changed = true;
    }
  }
  tail = tail.slice(-200); // enough for a match split between two messages
  if (changed) drawSteps();
}

// ------------------------------------------------------------------ screen

function layout() {
  if (!canvas) return;
  const box = $('stage').getBoundingClientRect();
  const pad = document.fullscreenElement ? 0 : 20;
  const w = api.mode?.w ?? 1024, h = api.mode?.h ?? 768;
  let k = Math.min((box.width - pad) / w, (box.height - pad) / h);
  if (k > 1 && !document.fullscreenElement) k = 1; // stay sharp
  canvas.style.width = Math.round(w * k) + 'px';
  canvas.style.height = Math.round(h * k) + 'px';
}
new ResizeObserver(layout).observe($('stage'));

function releaseKeys() {
  for (const code of held) post({ t: 'key', code, down: false });
  held.clear();
}

function newCanvas() {
  canvas?.remove();
  canvas = document.createElement('canvas');
  canvas.width = 1024;
  canvas.height = 768;
  canvas.tabIndex = 0;
  canvas.setAttribute('aria-label', '가상 컴퓨터 화면');
  $('stage').append(canvas);
  api.mode = null;
  layout();

  const key = (code, down) => {
    if (down === held.has(code)) return; // auto-repeat is up to the guest
    if (down) held.add(code); else held.delete(code);
    post({ t: 'key', code, down });
  };
  canvas.addEventListener('keydown', (e) => {
    const code = KEYCODES[e.code];
    if (!code) return;
    e.preventDefault();
    key(code, true);
  });
  canvas.addEventListener('keyup', (e) => {
    const code = KEYCODES[e.code];
    if (!code) return;
    e.preventDefault();
    key(code, false);
  });
  canvas.addEventListener('blur', releaseKeys);

  const move = (e) => {
    const r = canvas.getBoundingClientRect();
    const at = (v, size) => Math.round(Math.max(0, Math.min(1, v / size)) * 32767);
    post({ t: 'move', x: at(e.clientX - r.left, r.width), y: at(e.clientY - r.top, r.height) });
  };
  canvas.addEventListener('pointermove', move);
  canvas.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    canvas.focus();
    canvas.setPointerCapture(e.pointerId);
    move(e);
    if (e.button < 3) key(BUTTONS[e.button], true);
  });
  // further buttons pressed during a drag arrive as pointermove
  const buttons = (e) => {
    for (const [i, mask] of [[0, 1], [1, 4], [2, 2]]) {
      if (e.type !== 'pointercancel' && e.buttons & mask) key(BUTTONS[i], true);
      else key(BUTTONS[i], false);
    }
  };
  canvas.addEventListener('pointermove', (e) => { if (e.button !== -1) buttons(e); });
  canvas.addEventListener('pointerup', (e) => { move(e); buttons(e); });
  canvas.addEventListener('pointercancel', buttons);
  canvas.addEventListener('contextmenu', (e) => e.preventDefault());
  let rest = [0, 0];
  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    const unit = e.deltaMode === 0 ? 100 : 3;
    rest = [rest[0] + e.deltaX / unit, rest[1] + e.deltaY / unit];
    const [dx, dy] = rest.map(Math.trunc);
    rest = [rest[0] - dx, rest[1] - dy];
    if (dx || dy) post({ t: 'wheel', dx, dy: -dy });
  }, { passive: false });
}

function setCursor({ visible, hot, px }) {
  if (!canvas) return;
  if (!visible) { canvas.style.cursor = api.graphics ? 'none' : 'default'; return; }
  const c = document.createElement('canvas');
  c.width = c.height = 64;
  // the guest sends premultiplied alpha
  for (let i = 0; i < px.length; i += 4) {
    const a = px[i + 3];
    if (a && a < 255) for (let k = 0; k < 3; k++) px[i + k] = Math.min(255, px[i + k] * 255 / a);
  }
  c.getContext('2d').putImageData(new ImageData(px, 64, 64), 0, 0);
  api.graphics = true;
  canvas.style.cursor = `url(${c.toDataURL()}) ${hot[0]} ${hot[1]}, default`;
}

// ------------------------------------------------------------------- power

function powerOff(text = '꺼짐') {
  worker?.terminate();
  worker = null;
  held.clear();
  setState('off', text);
  $('meter').textContent = '';
}

function powerOn() {
  worker?.terminate();
  held.clear();
  const profile = $('profile').value;
  const view = params.get('view') ?? (profile === 'desktop' ? 'screen' : 'serial');
  newCanvas();
  term.reset();
  tail = '';
  Object.assign(api, { steps: {}, stats: null, serial: '', graphics: false });
  steps = (STEPS[profile] ?? STEPS.shell).map(([name, re]) => ({ name, re, at: null }));
  drawSteps();
  setState('loading', '불러오는 중');
  notice('이미지를 불러오는 중입니다.');
  t0 = performance.now();

  const w = worker = new Worker(new URL('worker.js', import.meta.url), { type: 'module' });
  w.onerror = (e) => fail(e.message || '워커를 시작하지 못했습니다.');
  w.onmessage = ({ data: d }) => {
    if (w !== worker) return; // a late message from the previous machine
    switch (d.t) {
      case 'progress':
        setState('loading', `불러오는 중 ${(d.got / 1048576).toFixed(1)} / ${(d.total / 1048576).toFixed(1)}MB`);
        break;
      case 'running':
        setState('on', '실행 중');
        notice('');
        break;
      case 'uart': onSerial(decoder.decode(d.data, { stream: true })); break;
      case 'mode': api.mode = { w: d.w, h: d.h }; layout(); break;
      case 'cursor': setCursor(d); break;
      case 'stats':
        api.stats = d;
        $('meter').textContent = `초당 ${Math.round(d.mips)}백만 명령, CPU ${Math.round(d.load * 100)}%`;
        break;
      case 'exit':
        if (d.reboot) powerOn();
        else { powerOff('정상 종료됨'); notice('컴퓨터가 꺼졌습니다.\n전원 켜기를 누르면 다시 부팅합니다.'); }
        break;
      case 'error': fail(d.message); break;
    }
  };
  const offscreen = canvas.transferControlToOffscreen();
  w.postMessage({ t: 'start', profile, canvas: offscreen, args: params.get('args') ?? '' }, [offscreen]);
  show(view);
}

function fail(message) {
  worker?.terminate();
  worker = null;
  setState('error', '오류');
  notice(`실행하지 못했습니다.\n${message}`);
  show('screen');
}

// ----------------------------------------------------------------- controls

$('tab-screen').onclick = () => show('screen');
$('tab-serial').onclick = () => show('serial');
$('power').onclick = () => {
  if (worker) { powerOff(); notice('전원을 껐습니다.'); } else powerOn();
};
$('restart').onclick = powerOn;
$('profile').onchange = powerOn;
$('full').onclick = () => {
  show('screen');
  $('view-screen').requestFullscreen();
};

try {
  const r = await fetch('images/manifest.json', { cache: 'no-cache' });
  if (!r.ok) throw new Error(`images/manifest.json: HTTP ${r.status}`);
  const manifest = await r.json();
  for (const [id, p] of Object.entries(manifest.profiles)) $('profile').add(new Option(p.title, id));
  $('profile').value = manifest.profiles[params.get('profile')] ? params.get('profile') : manifest.default;
  powerOn();
} catch (e) {
  fail(e.message);
}
