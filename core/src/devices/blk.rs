//! virtio block device. The disk is split into chunks that the host supplies
//! on demand; once present, a chunk is ordinary memory and also holds the
//! guest's writes. Requests touching a missing chunk wait in `parked`.

use super::virtio::{Chain, Kind, Virtio};
use crate::machine::Machine;

const SECTOR: u64 = 512;
const T_IN: u32 = 0;
const T_OUT: u32 = 1;
const T_FLUSH: u32 = 4;
const T_GET_ID: u32 = 8;
const OK: u8 = 0;
const IOERR: u8 = 1;
const UNSUPP: u8 = 2;

pub struct Blk {
    size: u64,
    chunk: usize,
    chunks: Vec<Option<Box<[u8]>>>,
    requested: Vec<bool>,
    /// chunks the host should fetch, oldest first
    pub wanted: std::collections::VecDeque<u32>,
    pub parked: Vec<Chain>,
    pub stat_read: u64,
    pub stat_written: u64,
}

impl Blk {
    pub const FEATURES: u64 = 1 << 2 | 1 << 9; // SEG_MAX, FLUSH

    pub fn new(size: u64, chunk: usize) -> Blk {
        let n = size.div_ceil(chunk as u64) as usize;
        Blk {
            size,
            chunk,
            chunks: (0..n).map(|_| None).collect(),
            requested: vec![false; n],
            wanted: Default::default(),
            parked: Vec::new(),
            stat_read: 0,
            stat_written: 0,
        }
    }

    pub fn config(&self, o: u32) -> u8 {
        match o {
            0..=7 => (self.size / SECTOR).to_le_bytes()[o as usize],
            12..=15 => 254u32.to_le_bytes()[o as usize - 12],
            _ => 0,
        }
    }

    pub fn has(&self, i: usize) -> bool {
        self.chunks.get(i).is_some_and(|c| c.is_some())
    }

    /// Installs a chunk unless it is already there (it may hold newer data).
    pub fn put(&mut self, i: usize, data: &[u8]) {
        if i < self.chunks.len() && self.chunks[i].is_none() {
            let mut b = vec![0u8; self.chunk].into_boxed_slice();
            let n = data.len().min(self.chunk);
            b[..n].copy_from_slice(&data[..n]);
            self.chunks[i] = Some(b);
            self.requested[i] = true;
        }
    }

    /// True when the range is present; otherwise asks the host for the rest.
    fn ensure(&mut self, off: u64, len: u64) -> bool {
        if len == 0 {
            return true;
        }
        let mut ok = true;
        for i in off / self.chunk as u64..=(off + len - 1) / self.chunk as u64 {
            let i = i as usize;
            if self.chunks[i].is_none() {
                ok = false;
                if !self.requested[i] {
                    self.requested[i] = true;
                    self.wanted.push_back(i as u32);
                }
            }
        }
        ok
    }

    /// Calls `f(chunk bytes, offset in request)` for each piece of a range
    /// that `ensure` has confirmed.
    fn each(&mut self, off: u64, len: usize, mut f: impl FnMut(&mut [u8], usize)) {
        let mut at = 0;
        while at < len {
            let p = off + at as u64;
            let (i, o) = ((p / self.chunk as u64) as usize, (p % self.chunk as u64) as usize);
            let n = (self.chunk - o).min(len - at);
            if let Some(c) = &mut self.chunks[i] {
                f(&mut c[o..o + n], at);
            }
            at += n;
        }
    }

    /// None: must wait. Some((status, bytes written to the guest)).
    fn request(&mut self, m: &mut Machine, c: &Chain) -> Option<(u8, u32)> {
        let wr = c.write_len();
        if wr == 0 {
            return Some((IOERR, 0));
        }
        let hdr = match c.gather(m, 0, 16) {
            Some(h) if h.len() == 16 => h,
            _ => return Some((IOERR, 0)),
        };
        let ty = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let sector = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
        let len = match ty {
            T_IN => wr - 1,
            T_OUT => c.read_len() - 16,
            T_FLUSH => return Some((OK, 0)),
            T_GET_ID => {
                let mut id = [0u8; 20];
                id[..10].copy_from_slice(b"rvweb-disk");
                let n = (wr - 1).min(20);
                let ok = c.scatter(m, 0, &id[..n]);
                return Some((if ok { OK } else { IOERR }, n as u32));
            }
            _ => return Some((UNSUPP, 0)),
        };
        let end = sector.checked_mul(SECTOR).and_then(|o| o.checked_add(len as u64));
        if len as u64 % SECTOR != 0 || len > 64 << 20 || !end.is_some_and(|e| e <= self.size) {
            return Some((IOERR, 0));
        }
        let off = sector * SECTOR;
        if !self.ensure(off, len as u64) {
            return None;
        }
        if ty == T_IN {
            let mut ok = true;
            self.each(off, len, |b, at| ok &= c.scatter(m, at, b));
            self.stat_read += len as u64;
            Some((if ok { OK } else { IOERR }, len as u32))
        } else {
            let Some(data) = c.gather(m, 16, len) else { return Some((IOERR, 0)) };
            self.each(off, len, |b, at| b.copy_from_slice(&data[at..at + b.len()]));
            self.stat_written += len as u64;
            Some((OK, 0))
        }
    }
}

pub fn process(v: &mut Virtio, m: &mut Machine) {
    let mut todo = match &mut v.kind {
        Kind::Blk(b) => std::mem::take(&mut b.parked),
        _ => return,
    };
    while let Some(c) = v.pop(m, 0) {
        todo.push(c);
    }
    for c in todo {
        let Kind::Blk(b) = &mut v.kind else { return };
        match b.request(m, &c) {
            None => b.parked.push(c),
            Some((status, n)) => {
                let len = c.write_len();
                if len > 0 {
                    c.scatter(m, len - 1, &[status]);
                }
                v.push(m, 0, c.head, n + 1);
            }
        }
    }
}
