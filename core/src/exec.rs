//! The interpreter loop and the generic floating point path.

use crate::decode::*;
use crate::fpu::{self, F32, F64, NV, NX, RNE};
use crate::machine::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Exit {
    Budget = 0,
    /// waiting for an interrupt
    Idle = 1,
    PowerOff = 2,
    Reboot = 3,
}

/// Instructions between two looks at the clock and the interrupt lines.
const SLICE: u64 = 8192;
const BOX: u64 = 0xffff_ffff_0000_0000;

#[inline(always)]
fn sx32(v: u32) -> u64 {
    v as i32 as i64 as u64
}
#[inline(always)]
fn unbox(v: u64) -> u64 {
    if v & BOX == BOX { v & 0xffff_ffff } else { F32.qnan() }
}

impl Machine {
    pub fn run(&mut self, budget: u64) -> Exit {
        let end = self.icount + budget;
        while self.icount < end {
            self.poll_lines();
            if self.wfi {
                if self.mip() & self.mie == 0 {
                    return Exit::Idle;
                }
                self.wfi = false;
            }
            self.exec(SLICE.min(end - self.icount) as i32);
            match self.dev.power {
                0 => {}
                1 => return Exit::PowerOff,
                _ => return Exit::Reboot,
            }
        }
        Exit::Budget
    }

    fn exec(&mut self, slice: i32) {
        let mut n = slice; // instructions left
        let mut synced = slice; // value of `n` already added to icount
        self.brk = true;

        'outer: loop {
            self.icount += (synced - n) as u64;
            synced = n;
            if self.brk {
                self.brk = false;
                self.take_interrupt();
                if self.wfi || self.dev.power != 0 {
                    return;
                }
            }
            if n <= 0 {
                return;
            }
            let code = match self.code_page(self.pc) {
                Ok(c) => c,
                Err(t) => {
                    self.trap(t);
                    // a handler that faults forever must still use up budget
                    n -= 1;
                    synced -= 1;
                    continue;
                }
            };
            let base = self.pc & !0xfff;
            let mut i = (self.pc & 0xfff) as usize >> 1;
            let tr = self.banks[self.ctx].r.as_ptr();
            let tw = self.banks[self.ctx].w.as_ptr();
            let x = self.x.as_mut_ptr();

            // Safety: register numbers come from the decoder and are < 64,
            // `i` is checked against the page size before every fetch, and
            // TLB entries only ever cover whole RAM pages.
            unsafe {
                macro_rules! r {
                    ($n:expr) => {
                        *x.add(($n & 63) as usize)
                    };
                }
                let mut d = *code.add(i);
                loop {
                    macro_rules! pc {
                        () => {
                            base + 2 * i as u64
                        };
                    }
                    macro_rules! next {
                        () => {{
                            i += d.hw();
                            if i >= 2048 {
                                self.pc = pc!();
                                continue 'outer;
                            }
                            d = *code.add(i);
                            continue;
                        }};
                    }
                    macro_rules! leave {
                        () => {{
                            self.pc = pc!() + 2 * d.hw() as u64;
                            continue 'outer;
                        }};
                    }
                    macro_rules! trap {
                        ($t:expr) => {{
                            let t = $t;
                            self.pc = pc!();
                            self.trap(t);
                            // not retired, but keep making progress
                            synced -= 1;
                            continue 'outer;
                        }};
                    }
                    macro_rules! illegal {
                        () => {
                            trap!(Trap { cause: cause::ILLEGAL, tval: d.imm as u32 as u64 })
                        };
                    }
                    macro_rules! jump {
                        ($t:expr) => {{
                            let t: u64 = $t;
                            if (t ^ base) < 4096 && n > 0 {
                                i = (t & 0xfff) as usize >> 1;
                                d = *code.add(i);
                                continue;
                            }
                            self.pc = t;
                            continue 'outer;
                        }};
                    }
                    macro_rules! w {
                        ($v:expr) => {{
                            let v: u64 = $v;
                            r!(d.rd) = v;
                            next!()
                        }};
                    }
                    macro_rules! imm {
                        () => {
                            d.imm as i64 as u64
                        };
                    }
                    macro_rules! branch {
                        ($a:ident, $b:ident, $c:expr) => {{
                            let $a = r!(d.rs1);
                            let $b = r!(d.rs2);
                            if $c {
                                jump!(pc!().wrapping_add(imm!()))
                            }
                            next!()
                        }};
                    }
                    macro_rules! load {
                        ($t:ty) => {{
                            let va = r!(d.rs1).wrapping_add(imm!());
                            let e = &*tr.add((va >> 12) as usize & (TLB_SIZE - 1));
                            const LEN: usize = std::mem::size_of::<$t>();
                            if va & (!0xfff | (LEN as u64 - 1)) == e.tag {
                                (e.add.wrapping_add(va as usize) as *const $t).read()
                            } else {
                                match self.load_slow(va, LEN) {
                                    Ok(v) => v as $t,
                                    Err(t) => trap!(t),
                                }
                            }
                        }};
                    }
                    macro_rules! ld {
                        ($t:ty, |$v:ident| $e:expr) => {{
                            let $v = load!($t);
                            r!(d.rd) = $e;
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }};
                    }
                    macro_rules! st {
                        ($t:ty, $v:expr) => {{
                            let va = r!(d.rs1).wrapping_add(imm!());
                            let v = $v;
                            let e = &*tw.add((va >> 12) as usize & (TLB_SIZE - 1));
                            const LEN: usize = std::mem::size_of::<$t>();
                            if va & (!0xfff | (LEN as u64 - 1)) == e.tag {
                                (e.add.wrapping_add(va as usize) as *mut $t).write(v as $t);
                                next!()
                            }
                            if let Err(t) = self.store_slow(va, LEN, v as u64) {
                                trap!(t)
                            }
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }};
                    }
                    macro_rules! csr {
                        (|$old:ident| $new:expr, $write:expr) => {{
                            // counters must not include this instruction yet
                            self.icount += (synced - n - 1) as u64;
                            synced = n + 1;
                            let num = d.imm as u32 >> 20;
                            let Some($old) = self.csr_read(num) else { illegal!() };
                            if $write {
                                let new = $new;
                                if self.csr_write(num, new).is_none() {
                                    illegal!()
                                }
                            }
                            r!(d.rd) = $old;
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }};
                    }
                    macro_rules! amo {
                        ($t:ty, |$a:ident, $b:ident| $e:expr) => {{
                            let va = r!(d.rs1);
                            let p = match self.atomic_ptr(va, std::mem::size_of::<$t>(), true) {
                                Ok(p) => p as *mut $t,
                                Err(t) => trap!(t),
                            };
                            let $a = p.read();
                            let $b = r!(d.rs2) as $t;
                            p.write($e);
                            r!(d.rd) = $a as i64 as u64;
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }};
                    }
                    macro_rules! lr {
                        ($t:ty) => {{
                            let va = r!(d.rs1);
                            match self.atomic_ptr(va, std::mem::size_of::<$t>(), false) {
                                Ok(p) => {
                                    self.resv = p as usize as u64;
                                    r!(d.rd) = (p as *const $t).read() as i64 as u64;
                                }
                                Err(t) => trap!(t),
                            }
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }};
                    }
                    macro_rules! sc {
                        ($t:ty) => {{
                            let va = r!(d.rs1);
                            match self.atomic_ptr(va, std::mem::size_of::<$t>(), true) {
                                Ok(p) => {
                                    let ok = self.resv == p as usize as u64;
                                    if ok {
                                        (p as *mut $t).write(r!(d.rs2) as $t);
                                    }
                                    self.resv = NO_TAG;
                                    r!(d.rd) = !ok as u64;
                                }
                                Err(t) => trap!(t),
                            }
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }};
                    }
                    macro_rules! need_fp {
                        () => {
                            if !self.fs_dirty && !self.enable_fp() {
                                illegal!()
                            }
                        };
                    }
                    macro_rules! farith {
                        (d, $op:tt, $soft:path) => {{
                            need_fp!();
                            let (a, b) = (self.f[(d.rs1 & 31) as usize], self.f[(d.rs2 & 31) as usize]);
                            let h = f64::from_bits(a) $op f64::from_bits(b);
                            let v = if self.fflags & NX != 0 && self.frm == RNE && fpu::plain64(h) {
                                h.to_bits()
                            } else {
                                if self.frm > 4 { illegal!() }
                                $soft(F64, a, b, self.frm, &mut self.fflags)
                            };
                            self.f[(d.rd & 31) as usize] = v;
                            next!()
                        }};
                        (s, $op:tt, $soft:path) => {{
                            need_fp!();
                            let (a, b) = (
                                unbox(self.f[(d.rs1 & 31) as usize]),
                                unbox(self.f[(d.rs2 & 31) as usize]),
                            );
                            let h = f32::from_bits(a as u32) $op f32::from_bits(b as u32);
                            let v = if self.fflags & NX != 0 && self.frm == RNE && fpu::plain32(h) {
                                h.to_bits() as u64
                            } else {
                                if self.frm > 4 { illegal!() }
                                $soft(F32, a, b, self.frm, &mut self.fflags)
                            };
                            self.f[(d.rd & 31) as usize] = v | BOX;
                            next!()
                        }};
                    }

                    n -= 1;
                    match d.op {
                        Op::Undec => {
                            // Not an instruction: undo the accounting.
                            n += 1;
                            let page = code as usize as *mut Decoded;
                            let host = self.ram.add(
                                (self.banks[self.fctx].x[(base >> 12) as usize & (TLB_SIZE - 1)].ppn as usize)
                                    << 12,
                            );
                            let lo = (host.add(2 * i) as *const u16).read() as u32;
                            let dec = if lo & 3 != 3 {
                                decode(lo)
                            } else if i == 2047 {
                                Decoded { op: Op::Cross, ..UNDEC }
                            } else {
                                decode(lo | ((host.add(2 * i + 2) as *const u16).read() as u32) << 16)
                            };
                            page.add(i).write(dec);
                            d = dec;
                            continue;
                        }
                        Op::Cross => {
                            n += 1;
                            match self.fetch_cross(pc!()) {
                                Ok(raw) => {
                                    d = decode(raw);
                                    continue;
                                }
                                Err(t) => {
                                    n -= 1;
                                    trap!(t)
                                }
                            }
                        }
                        Op::Illegal => illegal!(),
                        Op::Nop => next!(),
                        Op::Lui | Op::Li => w!(imm!()),
                        Op::Mv => w!(r!(d.rs1)),
                        Op::Auipc => w!(pc!().wrapping_add(imm!())),
                        Op::J => jump!(pc!().wrapping_add(imm!())),
                        Op::Jal => {
                            r!(d.rd) = pc!() + 2 * d.hw() as u64;
                            jump!(pc!().wrapping_add(imm!()))
                        }
                        Op::Jalr => {
                            let t = r!(d.rs1).wrapping_add(imm!()) & !1;
                            r!(d.rd) = pc!() + 2 * d.hw() as u64;
                            jump!(t)
                        }
                        Op::Beq => branch!(a, b, a == b),
                        Op::Bne => branch!(a, b, a != b),
                        Op::Blt => branch!(a, b, (a as i64) < b as i64),
                        Op::Bge => branch!(a, b, a as i64 >= b as i64),
                        Op::Bltu => branch!(a, b, a < b),
                        Op::Bgeu => branch!(a, b, a >= b),

                        Op::Lb => ld!(i8, |v| v as i64 as u64),
                        Op::Lh => ld!(i16, |v| v as i64 as u64),
                        Op::Lw => ld!(i32, |v| v as i64 as u64),
                        Op::Ld => ld!(u64, |v| v),
                        Op::Lbu => ld!(u8, |v| v as u64),
                        Op::Lhu => ld!(u16, |v| v as u64),
                        Op::Lwu => ld!(u32, |v| v as u64),
                        Op::Sb => st!(u8, r!(d.rs2)),
                        Op::Sh => st!(u16, r!(d.rs2)),
                        Op::Sw => st!(u32, r!(d.rs2)),
                        Op::Sd => st!(u64, r!(d.rs2)),

                        Op::Addi => w!(r!(d.rs1).wrapping_add(imm!())),
                        Op::Slti => w!(((r!(d.rs1) as i64) < d.imm as i64) as u64),
                        Op::Sltiu => w!((r!(d.rs1) < imm!()) as u64),
                        Op::Xori => w!(r!(d.rs1) ^ imm!()),
                        Op::Ori => w!(r!(d.rs1) | imm!()),
                        Op::Andi => w!(r!(d.rs1) & imm!()),
                        Op::Slli => w!(r!(d.rs1) << (d.imm & 63)),
                        Op::Srli => w!(r!(d.rs1) >> (d.imm & 63)),
                        Op::Srai => w!((r!(d.rs1) as i64 >> (d.imm & 63)) as u64),
                        Op::Addiw => w!(sx32((r!(d.rs1) as u32).wrapping_add(d.imm as u32))),
                        Op::Slliw => w!(sx32((r!(d.rs1) as u32) << (d.imm & 31))),
                        Op::Srliw => w!(sx32(r!(d.rs1) as u32 >> (d.imm & 31))),
                        Op::Sraiw => w!((r!(d.rs1) as i32 >> (d.imm & 31)) as i64 as u64),

                        Op::Add => w!(r!(d.rs1).wrapping_add(r!(d.rs2))),
                        Op::Sub => w!(r!(d.rs1).wrapping_sub(r!(d.rs2))),
                        Op::Sll => w!(r!(d.rs1) << (r!(d.rs2) & 63)),
                        Op::Slt => w!(((r!(d.rs1) as i64) < r!(d.rs2) as i64) as u64),
                        Op::Sltu => w!((r!(d.rs1) < r!(d.rs2)) as u64),
                        Op::Xor => w!(r!(d.rs1) ^ r!(d.rs2)),
                        Op::Srl => w!(r!(d.rs1) >> (r!(d.rs2) & 63)),
                        Op::Sra => w!((r!(d.rs1) as i64 >> (r!(d.rs2) & 63)) as u64),
                        Op::Or => w!(r!(d.rs1) | r!(d.rs2)),
                        Op::And => w!(r!(d.rs1) & r!(d.rs2)),
                        Op::Addw => w!(sx32((r!(d.rs1) as u32).wrapping_add(r!(d.rs2) as u32))),
                        Op::Subw => w!(sx32((r!(d.rs1) as u32).wrapping_sub(r!(d.rs2) as u32))),
                        Op::Sllw => w!(sx32((r!(d.rs1) as u32) << (r!(d.rs2) & 31))),
                        Op::Srlw => w!(sx32(r!(d.rs1) as u32 >> (r!(d.rs2) & 31))),
                        Op::Sraw => w!((r!(d.rs1) as i32 >> (r!(d.rs2) & 31)) as i64 as u64),

                        Op::Mul => w!(r!(d.rs1).wrapping_mul(r!(d.rs2))),
                        Op::Mulh => w!(((r!(d.rs1) as i64 as i128
                            * r!(d.rs2) as i64 as i128) >> 64) as u64),
                        Op::Mulhsu => w!(((r!(d.rs1) as i64 as i128
                            * r!(d.rs2) as i128) >> 64) as u64),
                        Op::Mulhu => w!(((r!(d.rs1) as u128 * r!(d.rs2) as u128) >> 64) as u64),
                        Op::Div => w!({
                            let (a, b) = (r!(d.rs1) as i64, r!(d.rs2) as i64);
                            if b == 0 { u64::MAX } else { a.wrapping_div(b) as u64 }
                        }),
                        Op::Divu => w!(r!(d.rs1).checked_div(r!(d.rs2)).unwrap_or(u64::MAX)),
                        Op::Rem => w!({
                            let (a, b) = (r!(d.rs1) as i64, r!(d.rs2) as i64);
                            if b == 0 { a as u64 } else { a.wrapping_rem(b) as u64 }
                        }),
                        Op::Remu => w!({
                            let (a, b) = (r!(d.rs1), r!(d.rs2));
                            if b == 0 { a } else { a % b }
                        }),
                        Op::Mulw => w!(sx32((r!(d.rs1) as u32).wrapping_mul(r!(d.rs2) as u32))),
                        Op::Divw => w!({
                            let (a, b) = (r!(d.rs1) as i32, r!(d.rs2) as i32);
                            if b == 0 { u64::MAX } else { a.wrapping_div(b) as i64 as u64 }
                        }),
                        Op::Divuw => w!(sx32(
                            (r!(d.rs1) as u32).checked_div(r!(d.rs2) as u32).unwrap_or(u32::MAX)
                        )),
                        Op::Remw => w!({
                            let (a, b) = (r!(d.rs1) as i32, r!(d.rs2) as i32);
                            (if b == 0 { a } else { a.wrapping_rem(b) }) as i64 as u64
                        }),
                        Op::Remuw => w!({
                            let (a, b) = (r!(d.rs1) as u32, r!(d.rs2) as u32);
                            sx32(if b == 0 { a } else { a % b })
                        }),

                        // Stores drop stale decoded pages on their own.
                        Op::FenceI => next!(),
                        Op::Ecall => trap!(Trap { cause: cause::ECALL_U + self.prv as u64, tval: 0 }),
                        Op::Ebreak => trap!(Trap { cause: cause::BREAKPOINT, tval: pc!() }),
                        Op::Sret => {
                            if !self.sret() {
                                illegal!()
                            }
                            continue 'outer;
                        }
                        Op::Mret => {
                            if !self.mret() {
                                illegal!()
                            }
                            continue 'outer;
                        }
                        Op::Wfi => {
                            if !self.do_wfi() {
                                illegal!()
                            }
                            leave!()
                        }
                        Op::SfenceVma => {
                            if self.prv == U || (self.prv == S && self.mstatus & TVM != 0) {
                                illegal!()
                            }
                            if d.rs1 == 0 && d.rs2 == 0 {
                                self.flush_tlb();
                            } else if d.rs1 == 0 {
                                self.flush_asid(r!(d.rs2) as u32 & 0xffff);
                            } else {
                                self.flush_page(r!(d.rs1));
                            }
                            leave!()
                        }
                        Op::Csrrw => {
                            let v = r!(d.rs1);
                            csr!(|old| v, true)
                        }
                        Op::Csrrs => {
                            let v = r!(d.rs1);
                            csr!(|old| old | v, d.rs1 != 0)
                        }
                        Op::Csrrc => {
                            let v = r!(d.rs1);
                            csr!(|old| old & !v, d.rs1 != 0)
                        }
                        Op::Csrrwi => csr!(|old| d.rs1 as u64, true),
                        Op::Csrrsi => csr!(|old| old | d.rs1 as u64, d.rs1 != 0),
                        Op::Csrrci => csr!(|old| old & !(d.rs1 as u64), d.rs1 != 0),

                        Op::LrW => lr!(i32),
                        Op::LrD => lr!(i64),
                        Op::ScW => sc!(u32),
                        Op::ScD => sc!(u64),
                        Op::AmoswapW => amo!(i32, |a, b| b),
                        Op::AmoaddW => amo!(i32, |a, b| a.wrapping_add(b)),
                        Op::AmoxorW => amo!(i32, |a, b| a ^ b),
                        Op::AmoandW => amo!(i32, |a, b| a & b),
                        Op::AmoorW => amo!(i32, |a, b| a | b),
                        Op::AmominW => amo!(i32, |a, b| a.min(b)),
                        Op::AmomaxW => amo!(i32, |a, b| a.max(b)),
                        Op::AmominuW => amo!(i32, |a, b| (a as u32).min(b as u32) as i32),
                        Op::AmomaxuW => amo!(i32, |a, b| (a as u32).max(b as u32) as i32),
                        Op::AmoswapD => amo!(i64, |a, b| b),
                        Op::AmoaddD => amo!(i64, |a, b| a.wrapping_add(b)),
                        Op::AmoxorD => amo!(i64, |a, b| a ^ b),
                        Op::AmoandD => amo!(i64, |a, b| a & b),
                        Op::AmoorD => amo!(i64, |a, b| a | b),
                        Op::AmominD => amo!(i64, |a, b| a.min(b)),
                        Op::AmomaxD => amo!(i64, |a, b| a.max(b)),
                        Op::AmominuD => amo!(i64, |a, b| (a as u64).min(b as u64) as i64),
                        Op::AmomaxuD => amo!(i64, |a, b| (a as u64).max(b as u64) as i64),

                        Op::Flw => {
                            need_fp!();
                            let v = load!(u32);
                            self.f[(d.rd & 31) as usize] = v as u64 | BOX;
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }
                        Op::Fld => {
                            need_fp!();
                            let v = load!(u64);
                            self.f[(d.rd & 31) as usize] = v;
                            if self.brk {
                                leave!()
                            }
                            next!()
                        }
                        Op::Fsw => {
                            need_fp!();
                            st!(u32, self.f[(d.rs2 & 31) as usize])
                        }
                        Op::Fsd => {
                            need_fp!();
                            st!(u64, self.f[(d.rs2 & 31) as usize])
                        }
                        Op::FaddS => farith!(s, +, fpu::add),
                        Op::FsubS => farith!(s, -, fpu::sub),
                        Op::FmulS => farith!(s, *, fpu::mul),
                        Op::FdivS => farith!(s, /, fpu::div),
                        Op::FaddD => farith!(d, +, fpu::add),
                        Op::FsubD => farith!(d, -, fpu::sub),
                        Op::FmulD => farith!(d, *, fpu::mul),
                        Op::FdivD => farith!(d, /, fpu::div),
                        Op::Fp => {
                            need_fp!();
                            if !self.fp_generic(d.imm as u32) {
                                illegal!()
                            }
                            next!()
                        }
                    }
                }
            }
        }
    }

    /// Executes any OP-FP or fused multiply-add encoding. False: illegal.
    #[inline(never)]
    pub fn fp_generic(&mut self, i: u32) -> bool {
        let rd = (i >> 7 & 31) as usize;
        let rs1 = (i >> 15 & 31) as usize;
        let rs2 = (i >> 20 & 31) as usize;
        let rs3 = (i >> 27) as usize;
        let f3 = i >> 12 & 7;
        let rm = if f3 == 7 { self.frm } else { f3 };
        let f7 = i >> 25;
        let dbl = match f7 & 3 {
            0 => false,
            1 => true,
            _ => return false,
        };
        let f = if dbl { F64 } else { F32 };
        let get = |v: u64| if dbl { v } else { unbox(v) };
        let (ra, rb) = (self.f[rs1], self.f[rs2]);
        let (a, b) = (get(ra), get(rb));
        let mut fl = self.fflags;
        let sign = if dbl { 1u64 << 63 } else { 1u64 << 31 };
        let rm_ok = rm <= 4;

        enum Out {
            F(u64),
            FAs(bool, u64),
            X(u64),
        }
        use Out::*;

        let out = if i & 0x7f != 0x53 {
            // fmadd, fmsub, fnmsub, fnmadd
            if !rm_ok {
                return false;
            }
            let c = get(self.f[rs3]);
            let (neg_p, neg_c) = match i & 0x7f {
                0x43 => (false, false),
                0x47 => (false, true),
                0x4b => (true, false),
                _ => (true, true),
            };
            let a = if neg_p { a ^ sign } else { a };
            let c = if neg_c { c ^ sign } else { c };
            F(fpu::fma(f, a, b, c, rm, &mut fl))
        } else {
            match f7 >> 2 {
                0 if rm_ok => F(fpu::add(f, a, b, rm, &mut fl)),
                1 if rm_ok => F(fpu::sub(f, a, b, rm, &mut fl)),
                2 if rm_ok => F(fpu::mul(f, a, b, rm, &mut fl)),
                3 if rm_ok => F(fpu::div(f, a, b, rm, &mut fl)),
                11 if rm_ok && rs2 == 0 => {
                    if dbl {
                        let h = f64::from_bits(a).sqrt();
                        if fl & NX != 0 && rm == RNE && fpu::plain64(h) {
                            F(h.to_bits())
                        } else {
                            F(fpu::sqrt(f, a, rm, &mut fl))
                        }
                    } else {
                        F(fpu::sqrt(f, a, rm, &mut fl))
                    }
                }
                4 => match f3 {
                    0 => F(a & !sign | b & sign),
                    1 => F(a & !sign | !b & sign),
                    2 => F(a ^ b & sign),
                    _ => return false,
                },
                5 if f3 <= 1 => F(fpu::minmax(f, a, b, f3 == 1, &mut fl)),
                20 => X(match f3 {
                    0 => fpu::le(f, a, b, &mut fl),
                    1 => fpu::lt(f, a, b, &mut fl),
                    2 => fpu::eq(f, a, b, &mut fl),
                    _ => return false,
                } as u64),
                8 if rm_ok && rs2 as u32 == !dbl as u32 => {
                    if dbl {
                        // double from single
                        let v = unbox(ra);
                        let h = f32::from_bits(v as u32) as f64;
                        if fpu::plain64(h) {
                            F(h.to_bits())
                        } else {
                            F(fpu::convert(F32, F64, v, rm, &mut fl))
                        }
                    } else {
                        F(fpu::convert(F64, F32, ra, rm, &mut fl))
                    }
                }
                24 if rm_ok && rs2 < 4 => {
                    let bits = if rs2 < 2 { 32 } else { 64 };
                    X(fpu::to_int(f, a, rs2 & 1 == 0, bits, rm, &mut fl))
                }
                26 if rm_ok && rs2 < 4 => {
                    let v = self.x[rs1];
                    let v = match rs2 {
                        0 => v as i32 as i64 as u64,
                        1 => v as u32 as u64,
                        _ => v,
                    };
                    F(fpu::from_int(f, v, rs2 & 1 == 0, rm, &mut fl))
                }
                28 if rs2 == 0 && f3 == 0 => X(if dbl { ra } else { sx32(ra as u32) }),
                28 if rs2 == 0 && f3 == 1 => X(fpu::classify(f, a)),
                30 if rs2 == 0 && f3 == 0 => FAs(dbl, self.x[rs1]),
                _ => return false,
            }
        };
        debug_assert!(fl & !31 == 0 && NV == 16);
        self.fflags = fl;
        match out {
            F(v) => self.f[rd] = if dbl { v } else { v | BOX },
            FAs(dd, v) => self.f[rd] = if dd { v } else { v | BOX },
            X(v) => {
                if rd != 0 {
                    self.x[rd] = v;
                }
            }
        }
        true
    }
}
