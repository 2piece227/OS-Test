//! virtio GPU, 2D commands only: one scanout plus a hardware cursor.

use super::virtio::{Chain, Kind, Virtio};
use crate::machine::Machine;
use std::collections::HashMap;

const GET_DISPLAY_INFO: u32 = 0x100;
const CREATE_2D: u32 = 0x101;
const UNREF: u32 = 0x102;
const SET_SCANOUT: u32 = 0x103;
const FLUSH: u32 = 0x104;
const TRANSFER_2D: u32 = 0x105;
const ATTACH: u32 = 0x106;
const DETACH: u32 = 0x107;
const UPDATE_CURSOR: u32 = 0x300;
const MOVE_CURSOR: u32 = 0x301;

const OK_NODATA: u32 = 0x1100;
const OK_DISPLAY_INFO: u32 = 0x1101;
const ERR_UNSPEC: u32 = 0x1200;
const ERR_OOM: u32 = 0x1201;
const ERR_SCANOUT: u32 = 0x1202;
const ERR_RESOURCE: u32 = 0x1203;
const ERR_PARAM: u32 = 0x1205;

const MAX_DIM: u32 = 8192;
const MAX_BYTES: usize = 128 << 20;
pub const CURSOR_DIM: u32 = 64;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}
impl Rect {
    fn inside(&self, w: u32, h: u32) -> bool {
        self.x.checked_add(self.w).is_some_and(|r| r <= w)
            && self.y.checked_add(self.h).is_some_and(|b| b <= h)
    }
    fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Rect { x, y, w: r.saturating_sub(x), h: b.saturating_sub(y) }
    }
    fn union(&self, o: &Rect) -> Rect {
        if self.w == 0 || self.h == 0 {
            return *o;
        }
        if o.w == 0 || o.h == 0 {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        let r = (self.x + self.w).max(o.x + o.w);
        let b = (self.y + self.h).max(o.y + o.h);
        Rect { x, y, w: r - x, h: b - y }
    }
}

struct Resource {
    w: u32,
    h: u32,
    /// byte positions of R, G, B, A inside a pixel; A is None for X formats
    order: [u8; 3],
    alpha: Option<u8>,
    data: Vec<u8>,
    backing: Vec<(u64, u32)>,
}

fn format(f: u32) -> Option<([u8; 3], Option<u8>)> {
    Some(match f {
        1 => ([2, 1, 0], Some(3)),   // B8G8R8A8
        2 => ([2, 1, 0], None),      // B8G8R8X8
        3 => ([1, 2, 3], Some(0)),   // A8R8G8B8
        4 => ([1, 2, 3], None),      // X8R8G8B8
        67 => ([0, 1, 2], Some(3)),  // R8G8B8A8
        68 => ([3, 2, 1], None),     // X8B8G8R8
        121 => ([3, 2, 1], Some(0)), // A8B8G8R8
        134 => ([0, 1, 2], None),    // R8G8B8X8
        _ => return None,
    })
}

pub struct Gpu {
    res: HashMap<u32, Resource>,
    bytes: usize,
    /// preferred mode
    pub w: u32,
    pub h: u32,
    events: u32,
    scan_res: u32,
    scan_rect: Rect,
    /// what is on screen, RGBA, scan_rect.w x scan_rect.h
    pub screen: Vec<u8>,
    pub dirty: Rect,
    pub cursor: Vec<u8>,
    pub cursor_hot: (u32, u32),
    pub cursor_visible: bool,
    /// bumped whenever the cursor picture changes
    pub cursor_serial: u32,
    pub flushes: u32,
}

struct Rd<'a>(&'a [u8], usize);
impl Rd<'_> {
    fn u32(&mut self) -> u32 {
        let v = self.0.get(self.1..self.1 + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        self.1 += 4;
        v
    }
    fn u64(&mut self) -> u64 {
        self.u32() as u64 | (self.u32() as u64) << 32
    }
    fn rect(&mut self) -> Rect {
        Rect { x: self.u32(), y: self.u32(), w: self.u32(), h: self.u32() }
    }
}

impl Gpu {
    pub fn new(w: u32, h: u32) -> Gpu {
        Gpu {
            res: HashMap::new(),
            bytes: 0,
            w,
            h,
            events: 0,
            scan_res: 0,
            scan_rect: Rect::default(),
            screen: Vec::new(),
            dirty: Rect::default(),
            cursor: vec![0; (CURSOR_DIM * CURSOR_DIM * 4) as usize],
            cursor_hot: (0, 0),
            cursor_visible: false,
            cursor_serial: 0,
            flushes: 0,
        }
    }
    pub fn reset(&mut self) {
        *self = Gpu { cursor_serial: self.cursor_serial + 1, ..Gpu::new(self.w, self.h) };
    }
    pub fn size(&self) -> (u32, u32) {
        (self.scan_rect.w, self.scan_rect.h)
    }
    pub fn config(&self, o: u32) -> u8 {
        match o {
            0..=3 => self.events.to_le_bytes()[o as usize],
            8 => 1, // scanouts
            _ => 0,
        }
    }
    pub fn write_config(&mut self, o: u32, v: u32) {
        if o == 4 {
            self.events &= !v;
        }
    }

    fn command(&mut self, m: &Machine, ty: u32, req: &[u8]) -> (u32, Vec<u8>) {
        let mut r = Rd(req, 24);
        let ok = (OK_NODATA, Vec::new());
        let err = |e: u32| (e, Vec::new());
        match ty {
            GET_DISPLAY_INFO => {
                let mut v = vec![0u8; 16 * 24];
                for (i, x) in [0, 0, self.w, self.h, 1, 0].into_iter().enumerate() {
                    v[4 * i..4 * i + 4].copy_from_slice(&u32::to_le_bytes(x));
                }
                (OK_DISPLAY_INFO, v)
            }
            CREATE_2D => {
                let (id, f, w, h) = (r.u32(), r.u32(), r.u32(), r.u32());
                if id == 0 || self.res.contains_key(&id) {
                    return err(ERR_RESOURCE);
                }
                let Some((order, alpha)) = format(f) else { return err(ERR_PARAM) };
                if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
                    return err(ERR_PARAM);
                }
                let size = (w * h * 4) as usize;
                if self.bytes + size > MAX_BYTES {
                    return err(ERR_OOM);
                }
                self.bytes += size;
                let data = vec![0; size];
                self.res.insert(id, Resource { w, h, order, alpha, data, backing: Vec::new() });
                ok
            }
            UNREF => {
                let id = r.u32();
                match self.res.remove(&id) {
                    Some(x) => {
                        self.bytes -= x.data.len();
                        if self.scan_res == id {
                            self.scan_res = 0;
                        }
                        ok
                    }
                    None => err(ERR_RESOURCE),
                }
            }
            SET_SCANOUT => {
                let rect = r.rect();
                let (scanout, id) = (r.u32(), r.u32());
                if scanout != 0 {
                    return err(ERR_SCANOUT);
                }
                if id == 0 {
                    self.scan_res = 0;
                    return ok;
                }
                let Some(x) = self.res.get(&id) else { return err(ERR_RESOURCE) };
                if rect.w == 0 || rect.h == 0 || !rect.inside(x.w, x.h) {
                    return err(ERR_PARAM);
                }
                if (rect.w, rect.h) != self.size() {
                    self.screen = vec![0; (rect.w * rect.h * 4) as usize];
                }
                self.scan_res = id;
                self.scan_rect = rect;
                self.present(&rect);
                ok
            }
            FLUSH => {
                let rect = r.rect();
                let id = r.u32();
                let Some(x) = self.res.get(&id) else { return err(ERR_RESOURCE) };
                if !rect.inside(x.w, x.h) {
                    return err(ERR_PARAM);
                }
                if id == self.scan_res {
                    self.present(&rect);
                }
                ok
            }
            TRANSFER_2D => {
                let rect = r.rect();
                let off = r.u64();
                let id = r.u32();
                let Some(x) = self.res.get_mut(&id) else { return err(ERR_RESOURCE) };
                if !rect.inside(x.w, x.h) {
                    return err(ERR_PARAM);
                }
                if rect.w == 0 || rect.h == 0 {
                    return ok;
                }
                let stride = x.w as usize * 4;
                let n = rect.w as usize * 4;
                if rect.w == x.w {
                    // full-width rows are contiguous on both sides
                    let at = rect.y as usize * stride;
                    let all = n * rect.h as usize;
                    return if copy_in(m, &x.backing, off, &mut x.data[at..at + all]) {
                        ok
                    } else {
                        err(ERR_UNSPEC)
                    };
                }
                for row in 0..rect.h as usize {
                    let at = (rect.y as usize + row) * stride + rect.x as usize * 4;
                    let src = off.wrapping_add((row * stride) as u64);
                    if !copy_in(m, &x.backing, src, &mut x.data[at..at + n]) {
                        return err(ERR_UNSPEC);
                    }
                }
                ok
            }
            ATTACH => {
                let (id, n) = (r.u32(), r.u32() as usize);
                let Some(x) = self.res.get_mut(&id) else { return err(ERR_RESOURCE) };
                if req.len() < 32 || (req.len() - 32) / 16 < n {
                    return err(ERR_PARAM);
                }
                x.backing.clear();
                for _ in 0..n {
                    let (addr, len) = (r.u64(), r.u32());
                    r.u32();
                    x.backing.push((addr, len));
                }
                ok
            }
            DETACH => match self.res.get_mut(&r.u32()) {
                Some(x) => {
                    x.backing.clear();
                    ok
                }
                None => err(ERR_RESOURCE),
            },
            UPDATE_CURSOR => {
                r.1 += 16; // position: the host draws the pointer itself
                let (id, hx, hy) = (r.u32(), r.u32(), r.u32());
                self.cursor_serial = self.cursor_serial.wrapping_add(1);
                self.cursor_visible = id != 0;
                if let Some(x) = self.res.get(&id) {
                    self.cursor_hot = (hx.min(CURSOR_DIM - 1), hy.min(CURSOR_DIM - 1));
                    self.cursor.fill(0);
                    let r = Rect { x: 0, y: 0, w: x.w.min(CURSOR_DIM), h: x.h.min(CURSOR_DIM) };
                    x.to_rgba(&r, &mut self.cursor, CURSOR_DIM as usize * 4, 0, 0);
                }
                ok
            }
            MOVE_CURSOR => ok,
            _ => err(ERR_UNSPEC),
        }
    }

    /// Copies a resource rectangle to the screen buffer.
    fn present(&mut self, rect: &Rect) {
        let s = self.scan_rect;
        let c = rect.intersect(&s);
        if c.w == 0 || c.h == 0 {
            return;
        }
        let Some(x) = self.res.get(&self.scan_res) else { return };
        let (dx, dy) = (c.x - s.x, c.y - s.y);
        x.to_rgba(&c, &mut self.screen, s.w as usize * 4, dx as usize, dy as usize);
        self.dirty = self.dirty.union(&Rect { x: dx, y: dy, w: c.w, h: c.h });
        self.flushes += 1;
    }
}

impl Resource {
    /// Converts `r`, which must lie inside the resource.
    fn to_rgba(&self, r: &Rect, dst: &mut [u8], dstride: usize, dx: usize, dy: usize) {
        let stride = self.w as usize * 4;
        let n = r.w as usize * 4;
        for row in 0..r.h as usize {
            let s = &self.data[(r.y as usize + row) * stride + r.x as usize * 4..][..n];
            let d = &mut dst[(dy + row) * dstride + dx * 4..][..n];
            if self.order == [2, 1, 0] {
                let force = if self.alpha.is_none() { 0xff00_0000 } else { 0 };
                for (s, d) in s.chunks_exact(4).zip(d.chunks_exact_mut(4)) {
                    let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                    let v = (v & 0xff00_ff00) | (v >> 16 & 0xff) | (v & 0xff) << 16 | force;
                    d.copy_from_slice(&v.to_le_bytes());
                }
                continue;
            }
            for (s, d) in s.chunks_exact(4).zip(d.chunks_exact_mut(4)) {
                for c in 0..3 {
                    d[c] = s[self.order[c] as usize];
                }
                d[3] = self.alpha.map_or(255, |a| s[a as usize]);
            }
        }
    }
}

/// Reads `out.len()` bytes at `off` of a scatter list.
fn copy_in(m: &Machine, backing: &[(u64, u32)], mut off: u64, out: &mut [u8]) -> bool {
    let mut at = 0;
    for &(pa, len) in backing {
        if off >= len as u64 {
            off -= len as u64;
            continue;
        }
        let n = ((len as u64 - off) as usize).min(out.len() - at);
        if n == 0 {
            break;
        }
        if !m.dma_read(pa.wrapping_add(off), &mut out[at..at + n]) {
            return false;
        }
        at += n;
        off = 0;
    }
    at == out.len()
}

pub fn process(v: &mut Virtio, m: &mut Machine, _q: usize) {
    for q in 0..2 {
        while let Some(c) = v.pop(m, q) {
            let n = respond(v, m, &c);
            v.push(m, q, c.head, n);
        }
    }
}

fn respond(v: &mut Virtio, m: &mut Machine, c: &Chain) -> u32 {
    let Some(req) = c.gather(m, 0, usize::MAX) else { return 0 };
    if req.len() < 24 {
        return 0;
    }
    let Kind::Gpu(g) = &mut v.kind else { return 0 };
    let ty = u32::from_le_bytes(req[0..4].try_into().unwrap());
    let (code, body) = g.command(m, ty, &req);
    let mut resp = vec![0u8; 24];
    resp[0..4].copy_from_slice(&code.to_le_bytes());
    if req[4] & 1 != 0 {
        resp[4] = 1; // fenced: echo flag, fence id and context
        resp[8..20].copy_from_slice(&req[8..20]);
    }
    resp.extend_from_slice(&body);
    resp.truncate(c.write_len());
    if c.scatter(m, 0, &resp) { resp.len() as u32 } else { 0 }
}
