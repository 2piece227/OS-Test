//! Platform-level interrupt controller: 31 level-triggered sources and two
//! contexts (0: M mode, 1: S mode).

const SOURCES: usize = 32;

pub struct Plic {
    prio: [u32; SOURCES],
    level: u32,
    /// claimed and not completed yet
    active: u32,
    enable: [u32; 2],
    threshold: [u32; 2],
}

impl Plic {
    pub fn new() -> Plic {
        Plic { prio: [0; SOURCES], level: 0, active: 0, enable: [0; 2], threshold: [0; 2] }
    }

    pub fn set_level(&mut self, irq: u32, on: bool) {
        if on {
            self.level |= 1 << irq;
        } else {
            self.level &= !(1 << irq);
        }
    }

    /// Highest priority source deliverable to `ctx`; ties go to the lowest id.
    fn best(&self, ctx: usize) -> u32 {
        let mut c = self.level & !self.active & self.enable[ctx];
        let (mut best, mut bp) = (0, self.threshold[ctx]);
        while c != 0 {
            let i = c.trailing_zeros();
            c &= c - 1;
            if self.prio[i as usize] > bp {
                best = i;
                bp = self.prio[i as usize];
            }
        }
        best
    }

    #[inline]
    pub fn pending(&self, ctx: usize) -> bool {
        self.level & !self.active & self.enable[ctx] != 0 && self.best(ctx) != 0
    }

    pub fn read(&mut self, o: u32) -> u32 {
        match o {
            0..=0x7f => self.prio[(o / 4) as usize],
            0x1000 => self.level & !self.active,
            0x2000 => self.enable[0],
            0x2080 => self.enable[1],
            0x20_0000 => self.threshold[0],
            0x20_1000 => self.threshold[1],
            0x20_0004 | 0x20_1004 => {
                let i = self.best((o >> 12 & 1) as usize);
                if i != 0 {
                    self.active |= 1 << i;
                }
                i
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, o: u32, v: u32) {
        match o {
            4..=0x7f => self.prio[(o / 4) as usize] = v & 7,
            0x2000 => self.enable[0] = v & !1,
            0x2080 => self.enable[1] = v & !1,
            0x20_0000 => self.threshold[0] = v & 7,
            0x20_1000 => self.threshold[1] = v & 7,
            0x20_0004 | 0x20_1004 => {
                if v > 0 && v < 32 && self.enable[(o >> 12 & 1) as usize] >> v & 1 != 0 {
                    self.active &= !(1 << v);
                }
            }
            _ => {}
        }
    }
}
