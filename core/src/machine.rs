//! Machine state, CSRs, traps and interrupts.

use crate::decode::{Decoded, UNDEC};
use crate::devices::Devices;

pub const RAM_BASE: u64 = 0x8000_0000;
pub const PAGE: usize = 4096;
/// mtime frequency advertised in the device tree
pub const TIMEBASE_HZ: u64 = 10_000_000;

pub const U: u8 = 0;
pub const S: u8 = 1;
pub const M: u8 = 3;

// mstatus fields
pub const SIE: u64 = 1 << 1;
pub const MIE: u64 = 1 << 3;
pub const SPIE: u64 = 1 << 5;
pub const MPIE: u64 = 1 << 7;
pub const SPP: u64 = 1 << 8;
pub const MPP: u64 = 3 << 11;
pub const FS: u64 = 3 << 13;
pub const MPRV: u64 = 1 << 17;
pub const SUM: u64 = 1 << 18;
pub const MXR: u64 = 1 << 19;
pub const TVM: u64 = 1 << 20;
pub const TW: u64 = 1 << 21;
pub const TSR: u64 = 1 << 22;
const XL: u64 = (2 << 32) | (2 << 34);
const MSTATUS_W: u64 =
    SIE | MIE | SPIE | MPIE | SPP | MPP | FS | MPRV | SUM | MXR | TVM | TW | TSR;
const SSTATUS_W: u64 = SIE | SPIE | SPP | FS | SUM | MXR;
const SSTATUS_R: u64 = SSTATUS_W | (3 << 32) | (1 << 63);

// interrupt bits
pub const SSIP: u64 = 1 << 1;
pub const MSIP: u64 = 1 << 3;
pub const STIP: u64 = 1 << 5;
pub const MTIP: u64 = 1 << 7;
pub const SEIP: u64 = 1 << 9;
pub const MEIP: u64 = 1 << 11;
const S_INTS: u64 = SSIP | STIP | SEIP;
const ALL_INTS: u64 = S_INTS | MSIP | MTIP | MEIP;

const STCE: u64 = 1 << 63;
const FIOM: u64 = 1;

pub mod cause {
    pub const FETCH_MISALIGNED: u64 = 0;
    pub const FETCH_ACCESS: u64 = 1;
    pub const ILLEGAL: u64 = 2;
    pub const BREAKPOINT: u64 = 3;
    pub const LOAD_ACCESS: u64 = 5;
    pub const STORE_MISALIGNED: u64 = 6;
    pub const LOAD_MISALIGNED: u64 = 4;
    pub const STORE_ACCESS: u64 = 7;
    pub const ECALL_U: u64 = 8;
    pub const FETCH_PAGE: u64 = 12;
    pub const LOAD_PAGE: u64 = 13;
    pub const STORE_PAGE: u64 = 15;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap {
    pub cause: u64,
    pub tval: u64,
}

pub const TLB_SIZE: usize = 256;
pub const NO_TAG: u64 = u64::MAX;

/// `add` turns a guest virtual address into a host pointer.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct TlbEntry {
    pub tag: u64,
    pub add: usize,
}
#[derive(Clone, Copy)]
pub struct FetchEntry {
    pub tag: u64,
    pub ppn: u32,
}
/// What one privilege context sees through the TLB.
///
/// Bank 0 belongs to M mode and bank 1 to S mode without SUM. Every address
/// space (ASID) that was used recently owns two more: one for U mode and one
/// for S mode with SUM, which may also touch user pages.
pub struct Bank {
    pub r: [TlbEntry; TLB_SIZE],
    pub w: [TlbEntry; TLB_SIZE],
    pub x: [FetchEntry; TLB_SIZE],
}
pub const BANK_M: usize = 0;
pub const BANK_S: usize = 1;
pub const SLOTS: usize = 8;
pub const NO_ASID: u32 = u32::MAX;

impl Bank {
    pub fn clear(&mut self) {
        for i in 0..TLB_SIZE {
            self.r[i].tag = NO_TAG;
            self.w[i].tag = NO_TAG;
            self.x[i].tag = NO_TAG;
        }
    }
    fn new() -> Bank {
        let d = TlbEntry { tag: NO_TAG, add: 0 };
        let f = FetchEntry { tag: NO_TAG, ppn: 0 };
        Bank { r: [d; TLB_SIZE], w: [d; TLB_SIZE], x: [f; TLB_SIZE] }
    }
}

pub type CodePage = [Decoded; PAGE / 2];
pub const NO_CODE: u32 = 0;

pub const PMP_UNKNOWN: u8 = 0xff;
pub const PMP_MIXED: u8 = 0x80;

pub struct Machine {
    // --- hot state
    /// x0..x31, then scratch slots (writes to x0 are redirected to 32)
    pub x: [u64; 64],
    pub f: [u64; 32],
    pub pc: u64,
    pub fflags: u32,
    pub frm: u32,
    /// mstatus.FS is Dirty, so FP instructions need no bookkeeping
    pub fs_dirty: bool,
    pub prv: u8,
    /// set when the execution loop must leave its fast path
    pub brk: bool,
    /// bank used by loads and stores
    pub ctx: usize,
    /// bank used by instruction fetches
    pub fctx: usize,
    pub banks: Vec<Bank>,
    /// ASID held by each slot; slot k owns banks 2 + 2k (U) and 3 + 2k (SUM)
    pub slot_asid: [u32; SLOTS],
    pub slot: usize,
    pub slot_next: usize,
    /// bank 1 holds translations that are not global
    pub s_local: bool,
    /// virtual range that covers every superpage seen since the last full flush
    pub super_lo: u64,
    pub super_hi: u64,
    /// instructions executed since reset
    pub icount: u64,

    // --- memory
    pub ram: *mut u8,
    pub ram_size: usize,
    /// RAM page number -> index into `code_pool` (0: not decoded)
    pub code_of: Vec<u32>,
    pub code_pool: Vec<Box<CodePage>>,
    /// RAM page number -> decoded page, or null
    pub code_ptr: Vec<*const Decoded>,
    pub code_owner: Vec<u32>,
    pub code_free: Vec<u32>,

    // --- CSRs
    pub mstatus: u64,
    pub medeleg: u64,
    pub mideleg: u64,
    pub mie: u64,
    /// software writable part of mip
    pub mip_sw: u64,
    /// device driven part of mip
    pub mip_hw: u64,
    pub mtvec: u64,
    pub mcounteren: u64,
    pub mcountinhibit: u64,
    pub menvcfg: u64,
    pub mscratch: u64,
    pub mepc: u64,
    pub mcause: u64,
    pub mtval: u64,
    pub mcycle_off: u64,
    pub minstret_off: u64,
    pub stvec: u64,
    pub scounteren: u64,
    pub senvcfg: u64,
    pub sscratch: u64,
    pub sepc: u64,
    pub scause: u64,
    pub stval: u64,
    pub stimecmp: u64,
    pub satp: u64,
    pub pmpcfg: [u8; 16],
    pub pmpaddr: [u64; 16],
    pub pmp_on: bool,
    pub pmp_locked: bool,
    /// PMP result per RAM page for S and U mode, see `pmp_ok`
    pub pmp_page: Vec<u8>,

    /// physical address reserved by LR, or NO_TAG
    pub resv: u64,
    pub wfi: bool,
    pub dev: Devices,
}

impl Machine {
    pub fn new(ram_mb: usize) -> Box<Machine> {
        let ram_size = ram_mb << 20;
        // 16 bytes of slack: unaligned accesses never cross a page through the
        // TLB, so this is only a safety margin
        let layout = std::alloc::Layout::from_size_align(ram_size + PAGE, PAGE).unwrap();
        let ram = unsafe { std::alloc::alloc_zeroed(layout) };
        assert!(!ram.is_null(), "out of memory");
        let mut m = Box::new(Machine {
            x: [0; 64],
            f: [0; 32],
            pc: RAM_BASE,
            fflags: 0,
            frm: 0,
            fs_dirty: false,
            prv: M,
            brk: false,
            ctx: BANK_M,
            fctx: BANK_M,
            banks: (0..2 + 2 * SLOTS).map(|_| Bank::new()).collect(),
            slot_asid: std::array::from_fn(|k| if k == 0 { 0 } else { NO_ASID }),
            slot: 0,
            slot_next: 1,
            s_local: false,
            super_lo: u64::MAX,
            super_hi: 0,
            icount: 0,
            ram,
            ram_size,
            code_of: vec![NO_CODE; ram_size / PAGE],
            code_pool: Vec::new(),
            code_ptr: vec![std::ptr::null(); ram_size / PAGE],
            code_owner: Vec::new(),
            code_free: Vec::new(),
            mstatus: XL,
            medeleg: 0,
            mideleg: 0,
            mie: 0,
            mip_sw: 0,
            mip_hw: 0,
            mtvec: 0,
            mcounteren: 0,
            mcountinhibit: 0,
            menvcfg: 0,
            mscratch: 0,
            mepc: 0,
            mcause: 0,
            mtval: 0,
            mcycle_off: 0,
            minstret_off: 0,
            stvec: 0,
            scounteren: 0,
            senvcfg: 0,
            sscratch: 0,
            sepc: 0,
            scause: 0,
            stval: 0,
            stimecmp: u64::MAX,
            satp: 0,
            pmpcfg: [0; 16],
            pmpaddr: [0; 16],
            pmp_on: false,
            pmp_locked: false,
            pmp_page: vec![PMP_UNKNOWN; ram_size / PAGE],
            resv: NO_TAG,
            wfi: false,
            dev: Devices::new(),
        });
        m.code_pool.push(Box::new([UNDEC; PAGE / 2])); // index 0 is "none"
        m.code_owner.push(0);
        m
    }

    // ---------------------------------------------------------------- modes

    /// Privilege used by loads and stores (honours MPRV).
    pub fn data_prv(&self) -> u8 {
        if self.mstatus & MPRV != 0 {
            ((self.mstatus & MPP) >> 11) as u8
        } else {
            self.prv
        }
    }

    pub fn update_ctx(&mut self) {
        self.ctx = match self.data_prv() {
            U => 2 + 2 * self.slot,
            S if self.mstatus & SUM != 0 => 3 + 2 * self.slot,
            S => BANK_S,
            _ => BANK_M,
        };
        self.fctx = match self.prv {
            U => 2 + 2 * self.slot,
            S => BANK_S,
            _ => BANK_M,
        };
        self.fs_dirty = self.mstatus & FS == FS;
        self.brk = true;
    }

    fn set_mstatus(&mut self, v: u64) {
        let old = self.mstatus;
        let mut v = (v & MSTATUS_W) | XL;
        if v & MPP == 2 << 11 {
            v = (v & !MPP) | (old & MPP); // MPP is WARL
        }
        self.mstatus = v;
        if (old ^ v) & MXR != 0 {
            self.flush_tlb();
        }
        self.update_ctx();
    }
    fn get_mstatus(&self) -> u64 {
        let sd = (self.mstatus & FS == FS) as u64;
        self.mstatus | sd << 63
    }

    /// Makes FP state usable; false when mstatus.FS is Off.
    #[cold]
    pub fn enable_fp(&mut self) -> bool {
        if self.mstatus & FS == 0 {
            return false;
        }
        self.mstatus |= FS;
        self.fs_dirty = true;
        true
    }

    // ----------------------------------------------------- interrupts, traps

    #[inline]
    pub fn mip(&self) -> u64 {
        self.mip_sw | self.mip_hw
    }

    /// Recomputes timer and external interrupt lines.
    pub fn poll_lines(&mut self) {
        let now = self.dev.clock.now(self.icount);
        let mut hw = 0;
        if now >= self.dev.clint.mtimecmp {
            hw |= MTIP;
        }
        if self.dev.clint.msip {
            hw |= MSIP;
        }
        if self.menvcfg & STCE != 0 && now >= self.stimecmp {
            hw |= STIP;
        }
        self.dev.update_irqs();
        if self.dev.plic.pending(0) {
            hw |= MEIP;
        }
        if self.dev.plic.pending(1) {
            hw |= SEIP;
        }
        self.mip_hw = hw;
    }

    /// Time at which the next enabled timer fires, in mtime ticks.
    pub fn next_timer(&self) -> u64 {
        let mut t = u64::MAX;
        if self.mie & MTIP != 0 {
            t = self.dev.clint.mtimecmp;
        }
        if self.mie & STIP != 0 && self.menvcfg & STCE != 0 {
            t = t.min(self.stimecmp);
        }
        t
    }

    /// Takes the highest priority pending interrupt, if any is enabled.
    pub fn take_interrupt(&mut self) -> bool {
        let p = self.mip() & self.mie;
        if p == 0 {
            return false;
        }
        let m_en = self.prv < M || self.mstatus & MIE != 0;
        let s_en = self.prv < S || (self.prv == S && self.mstatus & SIE != 0);
        let mut c = if m_en { p & !self.mideleg } else { 0 };
        if c == 0 && s_en {
            c = p & self.mideleg;
        }
        if c == 0 {
            return false;
        }
        for bit in [11u64, 3, 7, 9, 1, 5] {
            if c >> bit & 1 != 0 {
                self.trap(Trap { cause: 1 << 63 | bit, tval: 0 });
                return true;
            }
        }
        false
    }

    /// Enters the trap handler. `self.pc` must be the faulting instruction.
    #[cold]
    pub fn trap(&mut self, t: Trap) {
        let int = t.cause >> 63 != 0;
        let code = t.cause & 63;
        let deleg = if int { self.mideleg } else { self.medeleg };
        let vec = |tv: u64| {
            let base = tv & !3;
            if int && tv & 1 != 0 { base + 4 * code } else { base }
        };
        let st = self.mstatus;
        if self.prv <= S && deleg >> code & 1 != 0 {
            self.scause = t.cause;
            self.sepc = self.pc;
            self.stval = t.tval;
            self.mstatus = (st & !(SPP | SPIE | SIE))
                | if self.prv == S { SPP } else { 0 }
                | if st & SIE != 0 { SPIE } else { 0 };
            self.prv = S;
            self.pc = vec(self.stvec);
        } else {
            self.mcause = t.cause;
            self.mepc = self.pc;
            self.mtval = t.tval;
            self.mstatus = (st & !(MPP | MPIE | MIE))
                | (self.prv as u64) << 11
                | if st & MIE != 0 { MPIE } else { 0 };
            self.prv = M;
            self.pc = vec(self.mtvec);
        }
        self.update_ctx();
    }

    pub fn mret(&mut self) -> bool {
        if self.prv != M {
            return false;
        }
        let st = self.mstatus;
        let mpp = ((st & MPP) >> 11) as u8;
        self.mstatus = (st & !(MPP | MIE)) | MPIE | if st & MPIE != 0 { MIE } else { 0 };
        if mpp != M {
            self.mstatus &= !MPRV;
        }
        self.prv = mpp;
        self.pc = self.mepc;
        self.update_ctx();
        true
    }

    pub fn sret(&mut self) -> bool {
        if self.prv == U || (self.prv == S && self.mstatus & TSR != 0) {
            return false;
        }
        let st = self.mstatus;
        self.prv = if st & SPP != 0 { S } else { U };
        self.mstatus = (st & !(SPP | SIE | MPRV)) | SPIE | if st & SPIE != 0 { SIE } else { 0 };
        self.pc = self.sepc;
        self.update_ctx();
        true
    }

    /// WFI: false means illegal instruction.
    pub fn do_wfi(&mut self) -> bool {
        if self.prv == U || (self.prv == S && self.mstatus & TW != 0) {
            return false;
        }
        self.wfi = true;
        self.brk = true;
        true
    }

    // ----------------------------------------------------------------- CSRs

    fn counter_ok(&self, bit: u64) -> bool {
        (self.prv == M || self.mcounteren >> bit & 1 != 0)
            && (self.prv != U || self.scounteren >> bit & 1 != 0)
    }
    fn stimecmp_ok(&self) -> bool {
        self.prv == M || (self.menvcfg & STCE != 0 && self.mcounteren & 2 != 0)
    }

    pub fn csr_read(&mut self, n: u32) -> Option<u64> {
        if (n >> 8 & 3) as u8 > self.prv {
            return None;
        }
        Some(match n {
            0x001..=0x003 => {
                if self.mstatus & FS == 0 {
                    return None;
                }
                match n {
                    1 => self.fflags as u64,
                    2 => self.frm as u64,
                    _ => (self.frm << 5 | self.fflags) as u64,
                }
            }
            0xc00 if self.counter_ok(0) => self.icount.wrapping_add(self.mcycle_off),
            0xc01 if self.counter_ok(1) => self.dev.clock.now(self.icount),
            0xc02 if self.counter_ok(2) => self.icount.wrapping_add(self.minstret_off),
            0xc03..=0xc1f if self.counter_ok(n as u64 & 31) => 0,

            0x100 => self.get_mstatus() & SSTATUS_R,
            0x104 => self.mie & self.mideleg,
            0x105 => self.stvec,
            0x106 => self.scounteren,
            0x10a => self.senvcfg,
            0x140 => self.sscratch,
            0x141 => self.sepc,
            0x142 => self.scause,
            0x143 => self.stval,
            0x144 => self.mip() & self.mideleg,
            0x14d if self.stimecmp_ok() => self.stimecmp,
            0x180 if !(self.prv == S && self.mstatus & TVM != 0) => self.satp,

            0x300 => self.get_mstatus(),
            0x301 => 2 << 62 | 0x14112d, // RV64 IMAFDC + S + U
            0x302 => self.medeleg,
            0x303 => self.mideleg,
            0x304 => self.mie,
            0x305 => self.mtvec,
            0x306 => self.mcounteren,
            0x30a => self.menvcfg,
            0x320 => self.mcountinhibit,
            0x323..=0x33f => 0,
            0x340 => self.mscratch,
            0x341 => self.mepc,
            0x342 => self.mcause,
            0x343 => self.mtval,
            0x344 => self.mip(),
            0x3a0 | 0x3a2 => {
                let b = (n & 2) as usize * 4;
                u64::from_le_bytes(self.pmpcfg[b..b + 8].try_into().unwrap())
            }
            0x3b0..=0x3bf => self.pmpaddr[(n & 15) as usize],
            // no debug triggers: tselect reads back as an unimplemented index
            0x7a0..=0x7a3 => 0,
            0xb00 => self.icount.wrapping_add(self.mcycle_off),
            0xb02 => self.icount.wrapping_add(self.minstret_off),
            0xb03..=0xb1f => 0,
            0xf11..=0xf15 => 0,
            _ => return None,
        })
    }

    pub fn csr_write(&mut self, n: u32, v: u64) -> Option<()> {
        if n >> 10 == 3 || (n >> 8 & 3) as u8 > self.prv {
            return None;
        }
        match n {
            0x001..=0x003 => {
                if self.mstatus & FS == 0 {
                    return None;
                }
                self.mstatus |= FS;
                self.fs_dirty = true;
                match n {
                    1 => self.fflags = v as u32 & 31,
                    2 => self.frm = v as u32 & 7,
                    _ => {
                        self.fflags = v as u32 & 31;
                        self.frm = v as u32 >> 5 & 7;
                    }
                }
            }
            0x100 => self.set_mstatus((self.mstatus & !SSTATUS_W) | (v & SSTATUS_W)),
            0x104 => {
                self.mie = (self.mie & !self.mideleg) | (v & self.mideleg);
                self.brk = true;
            }
            0x105 => self.stvec = v & !2,
            0x106 => self.scounteren = v & 0xffff_ffff,
            0x10a => self.senvcfg = v & FIOM,
            0x140 => self.sscratch = v,
            0x141 => self.sepc = v & !1,
            0x142 => self.scause = v,
            0x143 => self.stval = v,
            0x144 => {
                let w = SSIP & self.mideleg;
                self.mip_sw = (self.mip_sw & !w) | (v & w);
                self.brk = true;
            }
            0x14d if self.stimecmp_ok() => {
                self.stimecmp = v;
                self.poll_lines();
                self.brk = true;
            }
            0x180 if !(self.prv == S && self.mstatus & TVM != 0) => {
                let mode = v >> 60;
                if mode == 0 || mode == 8 {
                    self.set_satp(v);
                }
                self.brk = true;
            }

            0x300 => self.set_mstatus(v),
            0x301 => {}
            0x302 => self.medeleg = v & 0xb3ff,
            0x303 => {
                self.mideleg = v & S_INTS;
                self.brk = true;
            }
            0x304 => {
                self.mie = v & ALL_INTS;
                self.brk = true;
            }
            0x305 => self.mtvec = v & !2,
            0x306 => self.mcounteren = v & 0xffff_ffff,
            0x30a => {
                self.menvcfg = v & (STCE | FIOM);
                if v & STCE != 0 {
                    self.mip_sw &= !STIP;
                }
                self.poll_lines();
                self.brk = true;
            }
            0x320 => self.mcountinhibit = 0,
            0x323..=0x33f => {}
            0x340 => self.mscratch = v,
            0x341 => self.mepc = v & !1,
            0x342 => self.mcause = v,
            0x343 => self.mtval = v,
            0x344 => {
                let mut w = SSIP | SEIP;
                if self.menvcfg & STCE == 0 {
                    w |= STIP;
                }
                self.mip_sw = (self.mip_sw & !w) | (v & w);
                self.brk = true;
            }
            0x3a0 | 0x3a2 => {
                let b = (n & 2) as usize * 4;
                for (i, c) in v.to_le_bytes().into_iter().enumerate() {
                    let r = &mut self.pmpcfg[b + i];
                    if *r & 0x80 == 0 {
                        // W without R is reserved
                        *r = if c & 3 == 2 { c & 0x9d } else { c & 0x9f };
                    }
                }
                self.pmp_changed();
            }
            0x3b0..=0x3bf => {
                let i = (n & 15) as usize;
                let next_locks = i < 15
                    && self.pmpcfg[i + 1] & 0x80 != 0
                    && self.pmpcfg[i + 1] >> 3 & 3 == 1;
                if self.pmpcfg[i] & 0x80 == 0 && !next_locks {
                    self.pmpaddr[i] = v & ((1 << 54) - 1);
                    self.pmp_changed();
                }
            }
            0x7a0..=0x7a3 => {}
            // The write takes effect after this instruction has retired.
            0xb00 => self.mcycle_off = v.wrapping_sub(self.icount).wrapping_sub(1),
            0xb02 => self.minstret_off = v.wrapping_sub(self.icount).wrapping_sub(1),
            0xb03..=0xb1f => {}
            _ => return None,
        }
        Some(())
    }

    fn pmp_changed(&mut self) {
        self.pmp_on = self.pmpcfg.iter().any(|c| c >> 3 & 3 != 0);
        self.pmp_locked = self.pmpcfg.iter().any(|c| c >> 3 & 3 != 0 && c & 0x80 != 0);
        self.pmp_page.fill(PMP_UNKNOWN);
        self.flush_tlb();
        self.brk = true;
    }
}
