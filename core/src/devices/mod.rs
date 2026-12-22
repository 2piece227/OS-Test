//! Everything on the bus that is not RAM.

pub mod plic;
pub mod uart;

use crate::machine::{Machine, TIMEBASE_HZ};
use plic::Plic;
use uart::Uart;

pub const SYSCON: u64 = 0x0010_0000;
pub const RTC: u64 = 0x0010_1000;
pub const CLINT: u64 = 0x0200_0000;
pub const PLIC: u64 = 0x0c00_0000;
pub const UART: u64 = 0x1000_0000;

pub const VIRTIO: u64 = 0x1000_1000;
pub const VIRTIO_SLOTS: usize = 5;

/// slot n uses IRQ_VIRTIO + n
pub const IRQ_VIRTIO: u32 = 1;
pub const IRQ_UART: u32 = 10;
pub const IRQ_RTC: u32 = 11;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    /// Milliseconds from an arbitrary origin, monotonic.
    fn now_ms() -> f64;
}

pub struct Clock {
    /// Virtual time advances with executed instructions, which makes test
    /// runs reproducible. Real time follows the host clock.
    pub virt: bool,
    /// instructions per tick in virtual mode
    pub ipt: u64,
    /// ticks added by idling in virtual mode
    pub skew: u64,
    origin: f64,
    last: u64,
    #[cfg(not(target_arch = "wasm32"))]
    start: std::time::Instant,
}
impl Clock {
    fn new() -> Clock {
        let mut c = Clock {
            virt: false,
            ipt: 10,
            skew: 0,
            origin: 0.0,
            last: 0,
            #[cfg(not(target_arch = "wasm32"))]
            start: std::time::Instant::now(),
        };
        c.origin = c.host_ms();
        c
    }
    #[cfg(target_arch = "wasm32")]
    fn host_ms(&self) -> f64 {
        unsafe { now_ms() }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn host_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1e3
    }
    /// Current mtime.
    pub fn now(&mut self, icount: u64) -> u64 {
        if self.virt {
            return icount / self.ipt + self.skew;
        }
        let t = ((self.host_ms() - self.origin) * (TIMEBASE_HZ as f64 / 1e3)) as u64;
        self.last = self.last.max(t);
        self.last
    }
}

pub struct Clint {
    pub msip: bool,
    pub mtimecmp: u64,
}

/// Goldfish RTC: nanoseconds since the epoch, read as two 32-bit halves.
pub struct Rtc {
    pub epoch_ns: u64,
    high: u32,
    alarm: [u32; 2],
    irq_enabled: u32,
}

pub struct Devices {
    pub clock: Clock,
    pub clint: Clint,
    pub plic: Plic,
    pub uart: Uart,
    pub rtc: Rtc,
    /// 1: power off requested, 2: reboot requested
    pub power: u32,
}

impl Devices {
    pub fn new() -> Devices {
        Devices {
            clock: Clock::new(),
            clint: Clint { msip: false, mtimecmp: u64::MAX },
            plic: Plic::new(),
            uart: Uart::new(),
            rtc: Rtc { epoch_ns: 0, high: 0, alarm: [0; 2], irq_enabled: 0 },
            power: 0,
        }
    }

    pub fn update_irqs(&mut self) {
        self.plic.set_level(IRQ_UART, self.uart.irq());
    }

    /// None: nothing answers at this address.
    pub fn read(&mut self, pa: u64, len: usize, icount: u64) -> Option<u64> {
        // registers are 32 or 64 bits wide; narrower reads extract bytes
        let sub = |v: u64, at: u64| v >> (8 * at);
        match pa {
            UART..=0x1000_00ff => Some(self.uart.read((pa - UART) as u32) as u64),
            CLINT..=0x0200_ffff => {
                let o = pa - CLINT;
                let v = match o & !7 {
                    0 => self.clint.msip as u64,
                    0x4000 => self.clint.mtimecmp,
                    0xbff8 => self.clock.now(icount),
                    _ => 0,
                };
                let v = sub(v, o & 7);
                Some(if len == 4 { v & 0xffff_ffff } else { v })
            }
            PLIC..=0x0fff_ffff if len == 4 => Some(self.plic.read((pa - PLIC) as u32) as u64),
            RTC..=0x0010_1fff => Some(match pa - RTC {
                0 => {
                    let t = self.rtc.epoch_ns + self.clock.now(icount) * (1_000_000_000 / TIMEBASE_HZ);
                    self.rtc.high = (t >> 32) as u32;
                    t & 0xffff_ffff
                }
                4 => self.rtc.high as u64,
                8 => self.rtc.alarm[0] as u64,
                12 => self.rtc.alarm[1] as u64,
                16 => self.rtc.irq_enabled as u64,
                _ => 0,
            }),
            SYSCON..=0x0010_0fff => Some(0),
            _ => None,
        }
    }
}

impl Machine {
    /// False: nothing answers at this address.
    pub fn mmio_write(&mut self, pa: u64, len: usize, v: u64) -> bool {
        let dev = &mut self.dev;
        match pa {
            UART..=0x1000_00ff => dev.uart.write((pa - UART) as u32, v as u8),
            CLINT..=0x0200_ffff => {
                let o = pa - CLINT;
                match (o, len) {
                    (0, 4 | 8) => dev.clint.msip = v & 1 != 0,
                    (0x4000, 8) => dev.clint.mtimecmp = v,
                    (0x4000, 4) => {
                        dev.clint.mtimecmp = dev.clint.mtimecmp >> 32 << 32 | v & 0xffff_ffff
                    }
                    (0x4004, 4) => {
                        dev.clint.mtimecmp = dev.clint.mtimecmp & 0xffff_ffff | v << 32
                    }
                    _ => {}
                }
            }
            PLIC..=0x0fff_ffff if len == 4 => dev.plic.write((pa - PLIC) as u32, v as u32),
            RTC..=0x0010_1fff => match pa - RTC {
                // The alarm is stored but never fires; Linux only uses it for
                // wake-up from suspend, which this machine does not have.
                8 => dev.rtc.alarm[0] = v as u32,
                12 => dev.rtc.alarm[1] = v as u32,
                16 => dev.rtc.irq_enabled = v as u32,
                _ => {}
            },
            SYSCON..=0x0010_0fff => match v & 0xffff {
                0x5555 => dev.power = 1,
                0x7777 => dev.power = 2,
                _ => {}
            },
            _ => return false,
        }
        true
    }
}
