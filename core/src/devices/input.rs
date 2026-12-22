//! virtio input: a keyboard and an absolute-position pointer (tablet).

use super::virtio::{Kind, Virtio};
use crate::machine::Machine;
use std::collections::VecDeque;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const EV_REP: u16 = 0x14;
pub const ABS_MAX: u32 = 32767;
/// Events kept while the guest has no free buffer.
const MAX_PENDING: usize = 1024;

pub struct Input {
    tablet: bool,
    select: u8,
    subsel: u8,
    pub pending: VecDeque<(u16, u16, u32)>,
}

impl Input {
    pub fn new(tablet: bool) -> Input {
        Input { tablet, select: 0, subsel: 0, pending: VecDeque::new() }
    }

    fn payload(&self) -> Vec<u8> {
        let bits = |codes: &[u16]| {
            let mut b = Vec::new();
            for &c in codes {
                let i = c as usize / 8;
                if b.len() <= i {
                    b.resize(i + 1, 0u8);
                }
                b[i] |= 1 << (c % 8);
            }
            b
        };
        match (self.select, self.subsel as u16) {
            (1, 0) => {
                if self.tablet { "rvweb tablet" } else { "rvweb keyboard" }.as_bytes().to_vec()
            }
            // bus type (virtual), vendor, product, version
            (3, 0) => [6u16, 0x7276, 1 + self.tablet as u16, 1]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect(),
            (0x11, EV_KEY) if self.tablet => bits(&[0x110, 0x111, 0x112]),
            (0x11, EV_KEY) => bits(&(1..=248).collect::<Vec<_>>()),
            (0x11, EV_REP) if !self.tablet => bits(&[0, 1]),
            (0x11, EV_REL) if self.tablet => bits(&[6, 8]), // hwheel, wheel
            (0x11, EV_ABS) if self.tablet => bits(&[0, 1]),
            // min, max, fuzz, flat, resolution
            (0x12, 0 | 1) if self.tablet => {
                [0, ABS_MAX, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn config(&self, o: u32) -> u8 {
        match o {
            0 => self.select,
            1 => self.subsel,
            2 => self.payload().len() as u8,
            8.. => self.payload().get(o as usize - 8).copied().unwrap_or(0),
            _ => 0,
        }
    }
    pub fn write_config(&mut self, o: u32, v: u8) {
        match o {
            0 => self.select = v,
            1 => self.subsel = v,
            _ => {}
        }
    }

    /// Queues a group of events followed by a sync marker.
    pub fn send(&mut self, events: &[(u16, u16, u32)]) {
        if self.pending.len() + events.len() >= MAX_PENDING {
            return;
        }
        self.pending.extend(events);
        self.pending.push_back((EV_SYN, 0, 0));
    }
}

pub fn key(code: u16, down: bool) -> (u16, u16, u32) {
    (EV_KEY, code, down as u32)
}
pub fn abs(axis: u16, v: u32) -> (u16, u16, u32) {
    (EV_ABS, axis, v.min(ABS_MAX))
}
pub fn wheel(axis: u16, v: i32) -> (u16, u16, u32) {
    (EV_REL, axis, v as u32)
}

pub fn process(v: &mut Virtio, m: &mut Machine) {
    // status queue: LED and repeat settings are acknowledged and ignored
    while let Some(c) = v.pop(m, 1) {
        v.push(m, 1, c.head, 0);
    }
    loop {
        let Kind::Input(i) = &mut v.kind else { return };
        if i.pending.is_empty() {
            return;
        }
        let Some(c) = v.pop(m, 0) else { return };
        let Kind::Input(i) = &mut v.kind else { return };
        let (t, code, val) = i.pending.pop_front().unwrap();
        let mut e = [0u8; 8];
        e[0..2].copy_from_slice(&t.to_le_bytes());
        e[2..4].copy_from_slice(&code.to_le_bytes());
        e[4..8].copy_from_slice(&val.to_le_bytes());
        let ok = c.scatter(m, 0, &e);
        v.push(m, 0, c.head, if ok { 8 } else { 0 });
    }
}
