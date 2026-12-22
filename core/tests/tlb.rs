//! Compares every TLB answer with a fresh page table walk while page tables,
//! address spaces and privilege change at random. Each change is followed by
//! exactly the fence that the privileged specification asks for, no more.

use rvweb_core::machine::{Machine, M, RAM_BASE, S, SUM, U};
use rvweb_core::mmu::Acc;

const V: u64 = 1;
const RWX: u64 = 2 | 4 | 8;
const USER: u64 = 16;
const GLOBAL: u64 = 32;
const SPACES: u64 = 12; // more than the TLB has slots for
const PAGES: u64 = 6;
const TABLES: u64 = RAM_BASE + 0x10_0000;
const GLOBAL_TABLES: u64 = RAM_BASE + 0x20_0000;
const GLOBAL_VA: u64 = 0xffff_ffc0_0000_0000;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % n
    }
}

fn put(m: &mut Machine, pa: u64, v: u64) {
    assert!(m.dma_write(pa, &v.to_le_bytes()));
}
fn pte(pa: u64, flags: u64) -> u64 {
    pa >> 12 << 10 | flags
}
fn root(space: u64) -> u64 {
    TABLES + space * 0x4000
}
/// Pages 0..PAGES: half of them share a TLB index with another one.
fn va_of(page: u64) -> u64 {
    0x40_0000 + (page / 2) * 0x1000 + (page % 2) * 0x10_0000
}
fn random_leaf(r: &mut Rng) -> u64 {
    let pa = RAM_BASE + 0x40_0000 + r.below(64) * 0x1000;
    match r.below(8) {
        0 => 0, // not mapped
        1 => pte(pa, V | 2 | USER),
        2 => pte(pa, V | RWX),
        _ => pte(pa, V | RWX | USER),
    }
}

fn check(m: &mut Machine, va: u64, r: &mut Rng) {
    let prv = m.prv;
    match r.below(3) {
        0 => {
            let want = m.translate(va, Acc::X, prv).map(|pa| (pa - RAM_BASE) >> 12);
            let got = m.code_page(va).map(|p| {
                (0..m.code_ptr.len()).find(|&i| m.code_ptr[i] == p).unwrap() as u64
            });
            assert_eq!(got, want, "fetch {va:#x}");
        }
        k => {
            let write = k == 2;
            let acc = if write { Acc::W } else { Acc::R };
            let want = m.translate(va, acc, prv).map(|pa| pa - RAM_BASE);
            let got = m.atomic_ptr(va, 8, write).map(|p| p as u64 - m.ram as u64);
            assert_eq!(got, want, "data {va:#x} write {write}");
        }
    }
}

fn run(seed: u64) {
    let mut r = Rng(seed);
    let mut m = Machine::new(16);
    // one PMP entry that opens everything, as OpenSBI would
    m.csr_write(0x3b0, u64::MAX).unwrap();
    m.csr_write(0x3a0, 0x1f).unwrap();
    assert_eq!(m.prv, M);

    // global region: 4 small pages and one 2 MB page
    put(&mut m, GLOBAL_TABLES, pte(GLOBAL_TABLES + 0x1000, V | GLOBAL));
    for i in 0..4 {
        let pa = RAM_BASE + 0x50_0000 + i * 0x1000;
        put(&mut m, GLOBAL_TABLES + 0x1000 + 8 * i, pte(pa, V | RWX | GLOBAL));
    }
    put(&mut m, GLOBAL_TABLES + 8, pte(RAM_BASE + 0x60_0000, V | RWX | GLOBAL));
    for s in 0..SPACES {
        let t = root(s);
        put(&mut m, t, pte(t + 0x1000, V));
        put(&mut m, t + 256 * 8, pte(GLOBAL_TABLES, V | GLOBAL));
        put(&mut m, t + 0x1000 + 2 * 8, pte(t + 0x2000, V));
    }
    let slot = |s: u64, p: u64| root(s) + 0x2000 + (va_of(p) >> 12 & 511) * 8;
    for s in 0..SPACES {
        for p in 0..PAGES {
            let v = random_leaf(&mut r);
            put(&mut m, slot(s, p), v);
        }
    }

    let mut cur = 0;
    let satp = |s: u64| 8 << 60 | (s + 1) << 44 | root(s) >> 12;
    m.prv = S;
    m.set_satp(satp(0));
    m.flush_tlb();
    m.update_ctx();
    for _ in 0..60_000 {
        match r.below(20) {
            0..=2 => {
                cur = r.below(SPACES);
                m.set_satp(satp(cur));
            }
            3..=5 => {
                m.prv = if r.below(2) == 0 { U } else { S };
                m.mstatus = if r.below(2) == 0 { m.mstatus | SUM } else { m.mstatus & !SUM };
                m.update_ctx();
            }
            6 | 7 => {
                // remap one page of any space, running or not
                let (s, p) = (r.below(SPACES), r.below(PAGES));
                let v = random_leaf(&mut r);
                put(&mut m, slot(s, p), v);
                match r.below(3) {
                    0 => m.flush_page(va_of(p)),
                    1 => m.flush_asid(s as u32 + 1),
                    _ => m.flush_tlb(),
                }
            }
            8 => {
                // global mappings need a fence for all address spaces
                let pa = RAM_BASE + r.below(4) * 0x20_0000 + 0x80_0000;
                put(&mut m, GLOBAL_TABLES + 8, pte(pa, V | RWX | GLOBAL));
                m.flush_page(GLOBAL_VA + 0x20_0000); // any address inside it
            }
            9..=11 => {
                let va = GLOBAL_VA + if r.below(2) == 0 {
                    r.below(4) * 0x1000
                } else {
                    0x20_0000 + r.below(512) * 0x1000
                };
                check(&mut m, va, &mut r);
            }
            _ => {
                let va = va_of(r.below(PAGES)) + 8 * r.below(512);
                check(&mut m, va, &mut r);
            }
        }
    }
    // the last slot must really be the current space
    assert_eq!(m.satp, satp(cur));
}

#[test]
fn tlb_agrees_with_page_tables() {
    for seed in 1..=12 {
        run(seed * 0x9e37_79b9_7f4a_7c15);
    }
}
