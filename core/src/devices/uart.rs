//! 16550A UART. The transmitter is infinitely fast; the receiver feeds the
//! guest from a host-side queue.

use std::collections::VecDeque;

pub struct Uart {
    ier: u8,
    lcr: u8,
    mcr: u8,
    scr: u8,
    dll: u8,
    dlm: u8,
    fifo: bool,
    /// "transmitter empty" interrupt is waiting to be reported
    thri: bool,
    pub rx: VecDeque<u8>,
    pub tx: Vec<u8>,
}

impl Uart {
    pub fn new() -> Uart {
        Uart {
            ier: 0,
            lcr: 0,
            mcr: 0,
            scr: 0,
            dll: 0,
            dlm: 0,
            fifo: false,
            thri: false,
            rx: VecDeque::new(),
            tx: Vec::new(),
        }
    }

    /// Interrupt identification without the FIFO bits; 1 means none.
    fn iid(&self) -> u8 {
        if self.ier & 1 != 0 && !self.rx.is_empty() {
            4
        } else if self.ier & 2 != 0 && self.thri {
            2
        } else {
            1
        }
    }

    #[inline]
    pub fn irq(&self) -> bool {
        self.ier & 3 != 0 && self.iid() != 1
    }

    pub fn read(&mut self, reg: u32) -> u8 {
        let dlab = self.lcr & 0x80 != 0;
        match reg {
            0 if dlab => self.dll,
            1 if dlab => self.dlm,
            0 => self.rx.pop_front().unwrap_or(0),
            1 => self.ier,
            2 => {
                let id = self.iid();
                if id == 2 {
                    self.thri = false;
                }
                id | if self.fifo { 0xc0 } else { 0 }
            }
            3 => self.lcr,
            4 => self.mcr,
            5 => 0x60 | !self.rx.is_empty() as u8,
            // carrier, data set ready and clear to send; loopback mirrors MCR
            6 if self.mcr & 0x10 != 0 => {
                (self.mcr & 1) << 5 | (self.mcr & 2) << 3 | (self.mcr & 0xc) << 4
            }
            6 => 0xb0,
            7 => self.scr,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u32, v: u8) {
        let dlab = self.lcr & 0x80 != 0;
        match reg {
            0 if dlab => self.dll = v,
            1 if dlab => self.dlm = v,
            0 => {
                if self.mcr & 0x10 != 0 {
                    self.rx.push_back(v);
                } else {
                    self.tx.push(v);
                }
                self.thri = true;
            }
            1 => {
                if v & 2 != 0 && self.ier & 2 == 0 {
                    self.thri = true;
                }
                self.ier = v & 15;
            }
            2 => {
                self.fifo = v & 1 != 0;
                if v & 2 != 0 {
                    self.rx.clear();
                }
            }
            3 => self.lcr = v,
            4 => self.mcr = v & 0x1f,
            7 => self.scr = v,
            _ => {}
        }
    }
}
