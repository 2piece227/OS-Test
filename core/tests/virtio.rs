//! Drives the virtio devices through their registers like a guest driver,
//! first correctly, then with garbage. Debug builds also check overflows.

use rvweb_core::devices::{blk::Blk, virtio::{Kind, Virtio}, VIRTIO};
use rvweb_core::machine::{Machine, RAM_BASE};

const DESC: u64 = RAM_BASE + 0x1000;
const AVAIL: u64 = RAM_BASE + 0x2000;
const USED: u64 = RAM_BASE + 0x3000;
const BUF: u64 = RAM_BASE + 0x10000;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn reg(m: &mut Machine, slot: usize, o: u64) -> u32 {
    m.dev.read(VIRTIO + 0x1000 * slot as u64 + o, 4, 0).unwrap() as u32
}
fn set(m: &mut Machine, slot: usize, o: u64, v: u32) {
    assert!(m.mmio_write(VIRTIO + 0x1000 * slot as u64 + o, 4, v as u64));
}
fn w(m: &mut Machine, pa: u64, b: &[u8]) {
    assert!(m.dma_write(pa, b));
}
fn r<const N: usize>(m: &Machine, pa: u64) -> [u8; N] {
    let mut b = [0; N];
    assert!(m.dma_read(pa, &mut b));
    b
}
fn desc(m: &mut Machine, i: u64, addr: u64, len: u32, flags: u16, next: u16) {
    let mut d = Vec::new();
    d.extend(addr.to_le_bytes());
    d.extend(len.to_le_bytes());
    d.extend(flags.to_le_bytes());
    d.extend(next.to_le_bytes());
    w(m, DESC + 16 * i, &d);
}

/// Feature negotiation and queue set-up as in the virtio specification.
fn init(m: &mut Machine, slot: usize) {
    set(m, slot, 0x70, 0);
    set(m, slot, 0x70, 1);
    set(m, slot, 0x70, 3);
    for sel in 0..2 {
        set(m, slot, 0x14, sel);
        let f = reg(m, slot, 0x10);
        set(m, slot, 0x24, sel);
        set(m, slot, 0x20, f);
    }
    set(m, slot, 0x70, 11);
    assert_eq!(reg(m, slot, 0x70), 11, "features accepted");
    set(m, slot, 0x30, 0);
    assert!(reg(m, slot, 0x34) >= 8);
    set(m, slot, 0x38, 8);
    for (o, a) in [(0x80, DESC), (0x90, AVAIL), (0xa0, USED)] {
        set(m, slot, o, a as u32);
        set(m, slot, o + 4, (a >> 32) as u32);
    }
    set(m, slot, 0x44, 1);
    set(m, slot, 0x70, 15);
}
fn submit(m: &mut Machine, slot: usize, head: u16) -> u32 {
    let idx = u16::from_le_bytes(r(m, AVAIL + 2));
    w(m, AVAIL + 4 + 2 * (idx % 8) as u64, &head.to_le_bytes());
    w(m, AVAIL + 2, &idx.wrapping_add(1).to_le_bytes());
    set(m, slot, 0x50, 0);
    u16::from_le_bytes(r(m, USED + 2)) as u32
}
fn machine() -> Box<Machine> {
    let mut m = Machine::new(4);
    m.dev.virtio[0] = Some(Virtio::new(Kind::Blk(Blk::new(1 << 20, 65536))));
    m
}
fn blk_req(m: &mut Machine, ty: u32, sector: u64, len: u32) -> u32 {
    let mut h = Vec::new();
    h.extend(ty.to_le_bytes());
    h.extend(0u32.to_le_bytes());
    h.extend(sector.to_le_bytes());
    w(m, BUF, &h);
    w(m, BUF + 0x100, &[0xff]);
    desc(m, 0, BUF, 16, 1, 1);
    desc(m, 1, BUF + 0x1000, len, if ty == 0 { 3 } else { 1 }, 2);
    desc(m, 2, BUF + 0x100, 1, 2, 0);
    submit(m, 0, 0)
}
fn with_blk<T>(m: &mut Machine, f: impl FnOnce(&mut Blk) -> T) -> T {
    match &mut m.dev.virtio[0] {
        Some(Virtio { kind: Kind::Blk(b), .. }) => f(b),
        _ => unreachable!(),
    }
}
fn supply(m: &mut Machine, i: usize, data: &[u8]) {
    with_blk(m, |b| b.put(i, data));
    m.with_virtio(0, |v, m| v.process(m, 0));
}

#[test]
fn block_read_waits_for_the_host_then_completes() {
    let mut m = machine();
    init(&mut m, 0);
    // sectors 127..129 straddle chunks 0 and 1
    assert_eq!(blk_req(&mut m, 0, 127, 1024), 0, "not finished yet");
    let wanted: Vec<u32> = with_blk(&mut m, |b| b.wanted.drain(..).collect());
    assert_eq!(wanted, [0, 1]);
    supply(&mut m, 1, &[2; 65536]);
    assert_eq!(u16::from_le_bytes(r(&m, USED + 2)), 0);
    supply(&mut m, 0, &[1; 65536]);
    assert_eq!(u16::from_le_bytes(r(&m, USED + 2)), 1);
    let d: [u8; 1024] = r(&m, BUF + 0x1000);
    assert!(d[..512].iter().all(|&b| b == 1) && d[512..].iter().all(|&b| b == 2));
    assert_eq!(r::<1>(&m, BUF + 0x100), [0], "status OK");
    assert_eq!(reg(&mut m, 0, 0x60) & 1, 1, "interrupt raised");
    set(&mut m, 0, 0x64, 1);
    assert_eq!(reg(&mut m, 0, 0x60), 0, "and acknowledged");
}

#[test]
fn block_write_reads_back_and_late_chunk_does_not_overwrite() {
    let mut m = machine();
    init(&mut m, 0);
    supply(&mut m, 0, &[]);
    let pat: Vec<u8> = (0..4096u32).map(|i| (i * 7 >> 3) as u8).collect();
    w(&mut m, BUF + 0x1000, &pat);
    assert_eq!(blk_req(&mut m, 1, 9, 4096), 1);
    supply(&mut m, 0, &[9; 65536]); // stale copy from the network
    w(&mut m, BUF + 0x1000, &[0; 4096]);
    assert_eq!(blk_req(&mut m, 0, 9, 4096), 2);
    assert_eq!(r::<4096>(&m, BUF + 0x1000)[..], pat[..]);
}

#[test]
fn block_rejects_out_of_range() {
    let mut m = machine();
    init(&mut m, 0);
    for sector in [2048, 2047, u64::MAX, u64::MAX / 512] {
        let before = u16::from_le_bytes(r(&m, USED + 2)) as u32;
        assert_eq!(blk_req(&mut m, 0, sector, 1024), before + 1);
        assert_eq!(r::<1>(&m, BUF + 0x100), [1], "I/O error for sector {sector}");
    }
}

#[test]
fn malformed_ring_asks_for_a_reset_and_recovers() {
    let mut m = machine();
    init(&mut m, 0);
    desc(&mut m, 0, BUF, 16, 1, 0); // a descriptor pointing at itself
    submit(&mut m, 0, 0);
    assert_ne!(reg(&mut m, 0, 0x70) & 0x40, 0, "NEEDS_RESET");
    w(&mut m, AVAIL, &[0; 64]);
    w(&mut m, USED, &[0; 64]);
    init(&mut m, 0);
    supply(&mut m, 0, &[5; 65536]);
    assert_eq!(blk_req(&mut m, 0, 0, 512), 1);
    assert_eq!(r::<1>(&m, BUF + 0x100), [0]);
}

#[test]
fn garbage_never_panics() {
    let mut rng = Rng(0x5eed_1234_abcd_9876);
    let mut m = machine();
    let ram = 4 << 20;
    for round in 0..60_000 {
        let slot = rng.below(5) as usize;
        if round % 7 == 0 {
            for a in [AVAIL, USED] {
                w(&mut m, a, &[0; 64]);
            }
            init(&mut m, slot);
        }
        // mostly plausible addresses, some at the edges, some wild
        let addr = |rng: &mut Rng| match rng.below(8) {
            0 => rng.next(),
            1 => RAM_BASE + ram - rng.below(64),
            2 => u64::MAX - rng.below(64),
            _ => BUF + rng.below(0x8000),
        };
        for i in 0..8 {
            let a = addr(&mut rng);
            let len = match rng.below(6) {
                0 => rng.next() as u32,
                1 => 0,
                _ => rng.below(5000) as u32,
            };
            let flags = if rng.below(10) == 0 { rng.next() as u16 } else { rng.below(8) as u16 };
            let next = if rng.below(10) == 0 { rng.next() as u16 } else { rng.below(8) as u16 };
            desc(&mut m, i, a, len, flags, next);
        }
        // plausible request headers
        let mut h = Vec::new();
        for i in 0..24 {
            h.extend(match (rng.below(6), i) {
                (0, _) => rng.next() as u32,
                (_, 0) => match slot {
                    1 => [0x100, 0x101, 0x102, 0x103, 0x104, 0x105, 0x106, 0x107, 0x300, 0x301]
                        [rng.below(10) as usize],
                    _ => rng.below(9) as u32,
                },
                _ => rng.below(70) as u32,
            }
            .to_le_bytes());
        }
        let at = BUF + rng.below(0x100) * 4;
        w(&mut m, at, &h);
        desc(&mut m, 0, at, 24 + rng.below(100) as u32, rng.below(2) as u16, 1);
        let head = if rng.below(20) == 0 { rng.next() as u16 } else { rng.below(8) as u16 };
        submit(&mut m, slot, head);
        if rng.below(50) == 0 {
            let o = rng.below(0x200) & !3;
            let v = rng.next() as u32;
            set(&mut m, slot, o, v);
            reg(&mut m, slot, o);
        }
        if rng.below(20) == 0 {
            supply(&mut m, rng.below(20) as usize, &[round as u8; 100]);
        }
    }
}
