//! Address translation (Sv39), PMP, the software TLB, RAM access and the
//! cache of decoded instructions.

use crate::decode::UNDEC;
use crate::machine::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Acc {
    R,
    W,
    X,
}

const PTE_V: u64 = 1;
const PTE_R: u64 = 2;
const PTE_W: u64 = 4;
const PTE_X: u64 = 8;
const PTE_U: u64 = 16;
const PTE_A: u64 = 64;
const PTE_D: u64 = 128;

const MAX_CODE_PAGES: usize = 3072; // 48 MB of decoded instructions

impl Machine {
    fn page_fault(acc: Acc, va: u64) -> Trap {
        let cause = match acc {
            Acc::R => cause::LOAD_PAGE,
            Acc::W => cause::STORE_PAGE,
            Acc::X => cause::FETCH_PAGE,
        };
        Trap { cause, tval: va }
    }
    fn access_fault(acc: Acc, va: u64) -> Trap {
        let cause = match acc {
            Acc::R => cause::LOAD_ACCESS,
            Acc::W => cause::STORE_ACCESS,
            Acc::X => cause::FETCH_ACCESS,
        };
        Trap { cause, tval: va }
    }

    pub fn flush_tlb(&mut self) {
        for t in self.tlb_r.iter_mut().chain(self.tlb_w.iter_mut()) {
            for e in t {
                e.tag = NO_TAG;
            }
        }
        for t in self.tlb_x.iter_mut() {
            for e in t {
                e.tag = NO_TAG;
            }
        }
        self.brk = true;
    }

    pub fn flush_page(&mut self, va: u64) {
        let i = (va >> 12) as usize & (TLB_SIZE - 1);
        for c in 0..4 {
            self.tlb_r[c][i].tag = NO_TAG;
            self.tlb_w[c][i].tag = NO_TAG;
            self.tlb_x[c][i & 63].tag = NO_TAG;
        }
        self.brk = true;
    }

    // ------------------------------------------------------------------ PMP

    fn pmp_range(&self, i: usize) -> Option<(u64, u64)> {
        let a = self.pmpaddr[i];
        match self.pmpcfg[i] >> 3 & 3 {
            0 => None,
            1 => {
                let lo = if i == 0 { 0 } else { self.pmpaddr[i - 1] << 2 };
                Some((lo, a << 2))
            }
            2 => Some((a << 2, (a << 2) + 4)),
            _ => {
                let n = a.trailing_ones();
                let base = (a & !((1u64 << n) - 1)) << 2;
                Some((base, base.saturating_add(8u64 << n)))
            }
        }
    }

    /// Returns (allowed, the answer holds for the whole page).
    fn pmp_check(&self, pa: u64, len: u64, acc: Acc, prv: u8) -> (bool, bool) {
        if !self.pmp_on {
            // Nothing is configured: only M mode would be allowed on real
            // hardware; the same rule applies here.
            return (prv == M, true);
        }
        if prv == M && !self.pmp_locked {
            return (true, true);
        }
        let page = pa & !0xfff;
        let mut uniform = true;
        for i in 0..16 {
            let Some((lo, hi)) = self.pmp_range(i) else { continue };
            if lo >= hi {
                continue;
            }
            if hi > page && lo < page + 4096 && !(lo <= page && hi >= page + 4096) {
                uniform = false;
            }
            if hi <= pa || lo >= pa + len {
                continue;
            }
            if !(lo <= pa && hi >= pa + len) {
                return (false, uniform); // partial match fails
            }
            let c = self.pmpcfg[i];
            if prv == M && c & 0x80 == 0 {
                return (true, uniform);
            }
            let bit = match acc {
                Acc::R => 1,
                Acc::W => 2,
                Acc::X => 4,
            };
            return (c & bit != 0, uniform);
        }
        (prv == M, uniform)
    }

    // ---------------------------------------------------------- translation

    /// Offset of `pa` in RAM when [pa, pa+len) lies inside it.
    #[inline]
    pub fn ram_off(&self, pa: u64, len: usize) -> Option<usize> {
        let o = pa.wrapping_sub(RAM_BASE);
        if o < self.ram_size as u64 && self.ram_size - o as usize >= len {
            Some(o as usize)
        } else {
            None
        }
    }

    /// Returns (physical address, page may be cached for writing).
    pub fn translate(&mut self, va: u64, acc: Acc, prv: u8) -> Result<(u64, bool), Trap> {
        if prv == M || self.satp >> 60 == 0 {
            return if va >> 56 != 0 { Err(Self::access_fault(acc, va)) } else { Ok((va, true)) };
        }
        let fault = Err(Self::page_fault(acc, va));
        if ((va as i64) << 25 >> 25) as u64 != va {
            return fault;
        }
        let mut table = (self.satp & 0xfff_ffff_ffff) << 12;
        for level in (0..3u32).rev() {
            let shift = 12 + 9 * level;
            let pte_pa = table + (va >> shift & 511) * 8;
            if !self.pmp_check(pte_pa, 8, Acc::R, S).0 {
                return Err(Self::access_fault(acc, va));
            }
            let Some(off) = self.ram_off(pte_pa, 8) else {
                return Err(Self::access_fault(acc, va));
            };
            let p = unsafe { self.ram.add(off) as *mut u64 };
            let pte = unsafe { p.read() };
            if pte & PTE_V == 0 || pte & (PTE_R | PTE_W) == PTE_W || pte >> 54 != 0 {
                return fault;
            }
            let ppn = pte >> 10 & 0xfff_ffff_ffff;
            if pte & (PTE_R | PTE_X) == 0 {
                if pte & (PTE_A | PTE_D | PTE_U) != 0 {
                    return fault;
                }
                table = ppn << 12;
                continue;
            }
            let sum = self.mstatus & SUM != 0;
            let priv_ok = if pte & PTE_U != 0 {
                prv == U || (sum && acc != Acc::X)
            } else {
                prv == S
            };
            let mxr = self.mstatus & MXR != 0;
            let perm_ok = match acc {
                Acc::R => pte & PTE_R != 0 || (mxr && pte & PTE_X != 0),
                Acc::W => pte & PTE_W != 0,
                Acc::X => pte & PTE_X != 0,
            };
            let span = (1u64 << (9 * level)) - 1;
            if !priv_ok || !perm_ok || ppn & span != 0 {
                return fault;
            }
            let want = pte | PTE_A | if acc == Acc::W { PTE_D } else { 0 };
            if want != pte {
                // the hardware updates A and D itself
                if !self.pmp_check(pte_pa, 8, Acc::W, S).0 {
                    return Err(Self::access_fault(acc, va));
                }
                unsafe { p.write(want) };
            }
            let page = ppn | (va >> 12 & span);
            return Ok((page << 12 | (va & 0xfff), true));
        }
        fault
    }

    /// Translates and PMP-checks an access that stays inside one page, then
    /// fills the TLB when the target is ordinary RAM.
    fn resolve(&mut self, va: u64, len: usize, acc: Acc) -> Result<u64, Trap> {
        let prv = self.data_prv();
        let (pa, _) = self.translate(va, acc, prv)?;
        let (ok, uniform) = self.pmp_check(pa, len as u64, acc, prv);
        if !ok {
            return Err(Self::access_fault(acc, va));
        }
        if let Some(off) = self.ram_off(pa, len) {
            let ppn = off >> 12;
            if acc == Acc::W && self.code_of[ppn] != NO_CODE {
                self.drop_code(ppn);
            }
            if uniform {
                let e = TlbEntry {
                    tag: va & !0xfff,
                    add: (self.ram as usize).wrapping_add(off).wrapping_sub(va as usize),
                };
                let i = (va >> 12) as usize & (TLB_SIZE - 1);
                if acc == Acc::W {
                    self.tlb_w[self.ctx][i] = e;
                } else {
                    self.tlb_r[self.ctx][i] = e;
                }
            }
        }
        Ok(pa)
    }

    #[cold]
    #[inline(never)]
    pub fn load_slow(&mut self, va: u64, len: usize) -> Result<u64, Trap> {
        if (va & 0xfff) as usize + len > 4096 {
            let mut v = 0;
            for i in 0..len {
                let b = self.load_slow(va.wrapping_add(i as u64), 1)?;
                v |= b << (8 * i);
            }
            return Ok(v);
        }
        let pa = self.resolve(va, len, Acc::R)?;
        if let Some(off) = self.ram_off(pa, len) {
            return Ok(unsafe { read_le(self.ram.add(off), len) });
        }
        if pa & (len as u64 - 1) != 0 {
            return Err(Trap { cause: cause::LOAD_MISALIGNED, tval: va });
        }
        match self.dev.read(pa, len, self.icount) {
            Some(v) => {
                // reads can have side effects, e.g. a PLIC claim
                self.poll_lines();
                self.brk = true;
                Ok(v)
            }
            None => Err(Self::access_fault(Acc::R, va)),
        }
    }

    #[cold]
    #[inline(never)]
    pub fn store_slow(&mut self, va: u64, len: usize, v: u64) -> Result<(), Trap> {
        if (va & 0xfff) as usize + len > 4096 {
            // fault before writing anything
            let next = (va | 0xfff).wrapping_add(1);
            self.resolve(va, 1, Acc::W)?;
            self.resolve(next, 1, Acc::W)?;
            for i in 0..len {
                self.store_slow(va.wrapping_add(i as u64), 1, v >> (8 * i) & 0xff)?;
            }
            return Ok(());
        }
        let pa = self.resolve(va, len, Acc::W)?;
        if let Some(off) = self.ram_off(pa, len) {
            unsafe { write_le(self.ram.add(off), len, v) };
            return Ok(());
        }
        if pa & (len as u64 - 1) != 0 {
            return Err(Trap { cause: cause::STORE_MISALIGNED, tval: va });
        }
        self.brk = true;
        if self.mmio_write(pa, len, v) {
            self.poll_lines();
            Ok(())
        } else {
            Err(Self::access_fault(Acc::W, va))
        }
    }

    /// Host pointer for LR (write = false) or SC/AMO (write = true).
    pub fn atomic_ptr(&mut self, va: u64, len: usize, write: bool) -> Result<*mut u8, Trap> {
        let acc = if write { Acc::W } else { Acc::R };
        let i = (va >> 12) as usize & (TLB_SIZE - 1);
        let e = if write { self.tlb_w[self.ctx][i] } else { self.tlb_r[self.ctx][i] };
        if va & (!0xfff | (len as u64 - 1)) == e.tag {
            return Ok(e.add.wrapping_add(va as usize) as *mut u8);
        }
        if va & (len as u64 - 1) != 0 {
            let cause = if write { cause::STORE_MISALIGNED } else { cause::LOAD_MISALIGNED };
            return Err(Trap { cause, tval: va });
        }
        let pa = self.resolve(va, len, acc)?;
        match self.ram_off(pa, len) {
            Some(off) => Ok(unsafe { self.ram.add(off) }),
            None => Err(Self::access_fault(acc, va)),
        }
    }

    // ---------------------------------------------------------- code pages

    fn fetch_pa(&mut self, va: u64) -> Result<u64, Trap> {
        let (pa, _) = self.translate(va, Acc::X, self.prv)?;
        if !self.pmp_check(pa, 2, Acc::X, self.prv).0 || self.ram_off(pa, 2).is_none() {
            return Err(Self::access_fault(Acc::X, va));
        }
        Ok(pa)
    }

    /// Decoded page containing `pc`.
    #[inline]
    pub fn code_page(&mut self, pc: u64) -> Result<*mut CodePage, Trap> {
        let i = (pc >> 12) as usize & 63;
        let e = self.tlb_x[self.prv as usize][i];
        let ppn = if e.tag == pc & !0xfff {
            e.ppn as usize
        } else {
            let pa = self.fetch_pa(pc)?;
            let ppn = ((pa - RAM_BASE) >> 12) as usize;
            self.tlb_x[self.prv as usize][i] = FetchEntry { tag: pc & !0xfff, ppn: ppn as u32 };
            ppn
        };
        let c = self.code_of[ppn] as usize;
        let c = if c != 0 { c } else { self.new_code(ppn) };
        Ok(&mut *self.code_pool[c] as *mut CodePage)
    }

    /// Raw instruction bits at `pc`, for instructions crossing a page.
    pub fn fetch_cross(&mut self, pc: u64) -> Result<u32, Trap> {
        let lo = self.fetch_pa(pc)?;
        let lo = unsafe { read_le(self.ram.add((lo - RAM_BASE) as usize), 2) };
        let hi = self.fetch_pa(pc.wrapping_add(2))?;
        let hi = unsafe { read_le(self.ram.add((hi - RAM_BASE) as usize), 2) };
        Ok((lo | hi << 16) as u32)
    }

    #[cold]
    fn new_code(&mut self, ppn: usize) -> usize {
        let c = if let Some(c) = self.code_free.pop() {
            self.code_pool[c as usize].fill(UNDEC);
            c as usize
        } else {
            if self.code_pool.len() > MAX_CODE_PAGES {
                for c in 1..self.code_pool.len() {
                    let owner = self.code_owner[c] as usize;
                    if self.code_of[owner] == c as u32 {
                        self.drop_code(owner);
                    }
                }
                return self.new_code(ppn);
            }
            self.code_pool.push(Box::new([UNDEC; PAGE / 2]));
            self.code_owner.push(0);
            self.code_pool.len() - 1
        };
        self.code_of[ppn] = c as u32;
        self.code_owner[c] = ppn as u32;
        // Stores to this page must now take the slow path so that they drop
        // the decoded copy.
        let lo = self.ram as usize + (ppn << 12);
        for t in self.tlb_w.iter_mut() {
            for e in t {
                if e.tag != NO_TAG && e.add.wrapping_add(e.tag as usize) == lo {
                    e.tag = NO_TAG;
                }
            }
        }
        c
    }

    /// Forgets the decoded copy of a RAM page.
    #[cold]
    pub fn drop_code(&mut self, ppn: usize) {
        let c = self.code_of[ppn];
        if c != NO_CODE {
            self.code_of[ppn] = NO_CODE;
            self.code_free.push(c);
            self.brk = true;
        }
    }

    // ------------------------------------------------- physical access (DMA)

    pub fn dma_read(&self, pa: u64, buf: &mut [u8]) -> bool {
        let Some(off) = self.ram_off(pa, buf.len()) else { return false };
        unsafe { std::ptr::copy_nonoverlapping(self.ram.add(off), buf.as_mut_ptr(), buf.len()) };
        true
    }

    pub fn dma_write(&mut self, pa: u64, buf: &[u8]) -> bool {
        if buf.is_empty() {
            return true;
        }
        let Some(off) = self.ram_off(pa, buf.len()) else { return false };
        for ppn in off >> 12..=(off + buf.len() - 1) >> 12 {
            self.drop_code(ppn);
        }
        unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr(), self.ram.add(off), buf.len()) };
        true
    }
}

#[inline]
pub unsafe fn read_le(p: *const u8, len: usize) -> u64 {
    match len {
        1 => p.read() as u64,
        2 => (p as *const u16).read_unaligned() as u64,
        4 => (p as *const u32).read_unaligned() as u64,
        _ => (p as *const u64).read_unaligned(),
    }
}
#[inline]
pub unsafe fn write_le(p: *mut u8, len: usize, v: u64) {
    match len {
        1 => p.write(v as u8),
        2 => (p as *mut u16).write_unaligned(v as u16),
        4 => (p as *mut u32).write_unaligned(v as u32),
        _ => (p as *mut u64).write_unaligned(v),
    }
}
