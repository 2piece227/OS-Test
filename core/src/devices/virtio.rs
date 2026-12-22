//! virtio 1.x over MMIO: transport, split virtqueues and device dispatch.
//! Every address and length here is chosen by the guest, so nothing may be
//! trusted: a malformed ring marks the device as needing a reset.

use super::blk::Blk;
use super::gpu::Gpu;
use super::input::Input;
use crate::machine::Machine;

const QUEUE_MAX: u32 = 256;
/// Upper bound for the bytes a device gathers from one request.
const MAX_GATHER: usize = 64 << 20;

const F_VERSION_1: u64 = 1 << 32;
const F_INDIRECT: u64 = 1 << 28;
const NEEDS_RESET: u32 = 0x40;

#[derive(Clone, Copy, Default)]
pub struct Queue {
    num: u32,
    ready: bool,
    desc: u64,
    avail: u64,
    used: u64,
    next_avail: u16,
    next_used: u16,
}

/// A request: the buffers to read, then those to write.
#[derive(Clone)]
pub struct Chain {
    pub head: u16,
    pub rd: Vec<(u64, u32)>,
    pub wr: Vec<(u64, u32)>,
}
impl Chain {
    pub fn read_len(&self) -> usize {
        self.rd.iter().map(|b| b.1 as usize).sum()
    }
    pub fn write_len(&self) -> usize {
        self.wr.iter().map(|b| b.1 as usize).sum()
    }
    /// Copies the device-readable bytes from `skip` on.
    pub fn gather(&self, m: &Machine, skip: usize, max: usize) -> Option<Vec<u8>> {
        let want = self.read_len().checked_sub(skip)?.min(max);
        if want > MAX_GATHER {
            return None;
        }
        let mut out = vec![0u8; want];
        let (mut at, mut skip) = (0, skip);
        for &(pa, len) in &self.rd {
            let len = len as usize;
            if skip >= len {
                skip -= len;
                continue;
            }
            let n = (len - skip).min(want - at);
            if n == 0 {
                break;
            }
            if !m.dma_read(pa.wrapping_add(skip as u64), &mut out[at..at + n]) {
                return None;
            }
            at += n;
            skip = 0;
        }
        Some(out)
    }
    /// Copies `data` into the device-writable buffers starting at `skip`.
    pub fn scatter(&self, m: &mut Machine, skip: usize, data: &[u8]) -> bool {
        let (mut at, mut skip) = (0, skip);
        for &(pa, len) in &self.wr {
            let len = len as usize;
            if skip >= len {
                skip -= len;
                continue;
            }
            let n = (len - skip).min(data.len() - at);
            if n == 0 {
                break;
            }
            if !m.dma_write(pa.wrapping_add(skip as u64), &data[at..at + n]) {
                return false;
            }
            at += n;
            skip = 0;
        }
        at == data.len()
    }
}

fn rd16(m: &Machine, pa: u64) -> Option<u16> {
    let mut b = [0; 2];
    m.dma_read(pa, &mut b).then(|| u16::from_le_bytes(b))
}

impl Queue {
    /// Ok(None): empty. Err: the ring is malformed.
    pub fn pop(&mut self, m: &Machine, indirect: bool) -> Result<Option<Chain>, ()> {
        if !self.ready || self.num == 0 {
            return Ok(None);
        }
        let avail_idx = rd16(m, self.avail.wrapping_add(2)).ok_or(())?;
        if avail_idx == self.next_avail {
            return Ok(None);
        }
        if avail_idx.wrapping_sub(self.next_avail) as u32 > self.num {
            return Err(());
        }
        let slot = self.next_avail as u32 % self.num;
        let head = rd16(m, self.avail.wrapping_add(4 + 2 * slot as u64)).ok_or(())?;
        self.next_avail = self.next_avail.wrapping_add(1);

        let mut c = Chain { head, rd: Vec::new(), wr: Vec::new() };
        let (mut table, mut size, mut idx) = (self.desc, self.num, head as u32);
        let mut in_indirect = false;
        let mut budget = 4096; // bounds loops in the chain
        loop {
            budget -= 1;
            if idx >= size || budget == 0 {
                return Err(());
            }
            let mut d = [0u8; 16];
            if !m.dma_read(table.wrapping_add(16 * idx as u64), &mut d) {
                return Err(());
            }
            let addr = u64::from_le_bytes(d[0..8].try_into().unwrap());
            let len = u32::from_le_bytes(d[8..12].try_into().unwrap());
            let flags = u16::from_le_bytes(d[12..14].try_into().unwrap());
            let next = u16::from_le_bytes(d[14..16].try_into().unwrap());
            if flags & 4 != 0 {
                if !indirect || in_indirect || flags & 1 != 0 || len == 0 || len % 16 != 0 {
                    return Err(());
                }
                in_indirect = true;
                table = addr;
                size = len / 16;
                idx = 0;
                continue;
            }
            if flags & 2 != 0 {
                c.wr.push((addr, len));
            } else {
                if !c.wr.is_empty() {
                    return Err(()); // readable buffers must come first
                }
                c.rd.push((addr, len));
            }
            if flags & 1 == 0 {
                return Ok(Some(c));
            }
            idx = next as u32;
        }
    }

    pub fn push(&mut self, m: &mut Machine, head: u16, len: u32) {
        let slot = self.next_used as u32 % self.num.max(1);
        let mut e = [0u8; 8];
        e[..4].copy_from_slice(&(head as u32).to_le_bytes());
        e[4..].copy_from_slice(&len.to_le_bytes());
        m.dma_write(self.used.wrapping_add(4 + 8 * slot as u64), &e);
        self.next_used = self.next_used.wrapping_add(1);
        m.dma_write(self.used.wrapping_add(2), &self.next_used.to_le_bytes());
    }
}

pub enum Kind {
    Blk(Blk),
    Gpu(Gpu),
    Input(Input),
    Rng,
}

pub struct Virtio {
    pub kind: Kind,
    pub queues: [Queue; 2],
    /// bit 0: used buffer, bit 1: configuration change
    pub int_status: u32,
    status: u32,
    dev_sel: u32,
    drv_sel: u32,
    drv_features: u64,
    queue_sel: u32,
}

impl Virtio {
    pub fn new(kind: Kind) -> Virtio {
        Virtio {
            kind,
            queues: [Queue::default(); 2],
            int_status: 0,
            status: 0,
            dev_sel: 0,
            drv_sel: 0,
            drv_features: 0,
            queue_sel: 0,
        }
    }
    fn device_id(&self) -> u32 {
        match self.kind {
            Kind::Blk(_) => 2,
            Kind::Rng => 4,
            Kind::Gpu(_) => 16,
            Kind::Input(_) => 18,
        }
    }
    fn features(&self) -> u64 {
        F_VERSION_1
            | F_INDIRECT
            | match self.kind {
                Kind::Blk(_) => Blk::FEATURES,
                _ => 0,
            }
    }
    fn queue_count(&self) -> u32 {
        match self.kind {
            Kind::Blk(_) | Kind::Rng => 1,
            _ => 2,
        }
    }
    pub fn driver_ok(&self) -> bool {
        self.status & 4 != 0 && self.status & NEEDS_RESET == 0
    }
    fn reset(&mut self) {
        self.queues = [Queue::default(); 2];
        self.int_status = 0;
        self.status = 0;
        self.drv_features = 0;
        self.queue_sel = 0;
        match &mut self.kind {
            Kind::Blk(b) => b.parked.clear(),
            Kind::Gpu(g) => g.reset(),
            Kind::Input(i) => i.pending.clear(),
            Kind::Rng => {}
        }
    }
    fn broken(&mut self) {
        self.status |= NEEDS_RESET;
        self.int_status |= 2;
    }

    pub fn pop(&mut self, m: &Machine, q: usize) -> Option<Chain> {
        if !self.driver_ok() {
            return None;
        }
        match self.queues[q].pop(m, self.drv_features & F_INDIRECT != 0) {
            Ok(c) => c,
            Err(()) => {
                self.broken();
                None
            }
        }
    }
    pub fn push(&mut self, m: &mut Machine, q: usize, head: u16, len: u32) {
        self.queues[q].push(m, head, len);
        self.int_status |= 1;
    }

    pub fn read(&mut self, o: u32, len: usize) -> u32 {
        if o >= 0x100 {
            let mut v = 0;
            for i in 0..len.min(4) as u32 {
                v |= (self.config_byte(o - 0x100 + i) as u32) << (8 * i);
            }
            return v;
        }
        let q = self.queues.get(self.queue_sel as usize).copied().unwrap_or_default();
        match o {
            0x00 => 0x7472_6976,
            0x04 => 2,
            0x08 => self.device_id(),
            0x0c => 0x6277_7672, // "rvwb"
            0x10 => match self.dev_sel {
                0 => self.features() as u32,
                1 => (self.features() >> 32) as u32,
                _ => 0,
            },
            0x34 if self.queue_sel < self.queue_count() => QUEUE_MAX,
            0x44 => q.ready as u32,
            0x60 => self.int_status,
            0x70 => self.status,
            // shared memory regions: a length of -1 means there is none
            0xb0..=0xbc => u32::MAX,
            _ => 0,
        }
    }

    fn config_byte(&self, o: u32) -> u8 {
        match &self.kind {
            Kind::Blk(b) => b.config(o),
            Kind::Gpu(g) => g.config(o),
            Kind::Input(i) => i.config(o),
            Kind::Rng => 0,
        }
    }

    /// Returns the index of a queue the driver has just notified.
    fn write(&mut self, o: u32, len: usize, v: u32) -> Option<usize> {
        if o >= 0x100 {
            match &mut self.kind {
                Kind::Input(i) => {
                    for b in 0..len.min(4) as u32 {
                        i.write_config(o - 0x100 + b, (v >> (8 * b)) as u8);
                    }
                }
                Kind::Gpu(g) => g.write_config(o - 0x100, v),
                _ => {}
            }
            return None;
        }
        let lo = |r: &mut u64| *r = *r >> 32 << 32 | v as u64;
        let hi = |r: &mut u64| *r = *r & 0xffff_ffff | (v as u64) << 32;
        let q = self.queues.get_mut(self.queue_sel as usize);
        match (o, q) {
            (0x14, _) => self.dev_sel = v,
            (0x20, _) => match self.drv_sel {
                0 => lo(&mut self.drv_features),
                1 => hi(&mut self.drv_features),
                _ => {}
            },
            (0x24, _) => self.drv_sel = v,
            (0x30, _) => self.queue_sel = v,
            (0x38, Some(q)) => {
                if v.is_power_of_two() && v <= QUEUE_MAX {
                    q.num = v;
                }
            }
            (0x44, Some(q)) => q.ready = v & 1 != 0,
            (0x50, _) if v < 2 => return Some(v as usize),
            (0x64, _) => self.int_status &= !v,
            (0x70, _) => {
                if v == 0 {
                    self.reset();
                } else {
                    let mut v = v;
                    // refuse feature sets that were never offered
                    if v & 8 != 0
                        && (self.drv_features & !self.features() != 0
                            || self.drv_features & F_VERSION_1 == 0)
                    {
                        v &= !8;
                    }
                    self.status = v | self.status & NEEDS_RESET;
                }
            }
            (0x80, Some(q)) => lo(&mut q.desc),
            (0x84, Some(q)) => hi(&mut q.desc),
            (0x90, Some(q)) => lo(&mut q.avail),
            (0x94, Some(q)) => hi(&mut q.avail),
            (0xa0, Some(q)) => lo(&mut q.used),
            (0xa4, Some(q)) => hi(&mut q.used),
            _ => {}
        }
        None
    }

    /// Serves everything queued. Also called when the host side has news.
    pub fn process(&mut self, m: &mut Machine, q: usize) {
        match self.kind {
            Kind::Blk(_) => super::blk::process(self, m),
            Kind::Gpu(_) => super::gpu::process(self, m, q),
            Kind::Input(_) => super::input::process(self, m),
            Kind::Rng => {
                while let Some(c) = self.pop(m, 0) {
                    let mut b = vec![0u8; c.write_len().min(4096)];
                    super::host_random(&mut b);
                    let n = if c.scatter(m, 0, &b) { b.len() } else { 0 };
                    self.push(m, 0, c.head, n as u32);
                }
            }
        }
    }
}

impl Machine {
    /// Runs `f` on a device while it also has access to the whole machine.
    pub fn with_virtio(&mut self, slot: usize, f: impl FnOnce(&mut Virtio, &mut Machine)) {
        if let Some(mut v) = self.dev.virtio.get_mut(slot).and_then(|v| v.take()) {
            f(&mut v, self);
            self.dev.virtio[slot] = Some(v);
        }
    }
    pub fn virtio_write(&mut self, slot: usize, o: u32, len: usize, v: u32) {
        self.with_virtio(slot, |d, m| {
            if let Some(q) = d.write(o, len, v) {
                d.process(m, q);
            }
        });
    }
}
