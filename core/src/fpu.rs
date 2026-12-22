//! IEEE 754 arithmetic with RISC-V rounding modes and exception flags.
//!
//! Wasm floating point only rounds to nearest-even and reports no flags, so a
//! full software implementation is the reference. `hard_*` helpers are used by
//! the interpreter only when the host result is provably identical (see
//! `Fpu::fast_ok`).

pub const NX: u32 = 1;
pub const UF: u32 = 2;
pub const OF: u32 = 4;
pub const DZ: u32 = 8;
pub const NV: u32 = 16;

pub const RNE: u32 = 0;
pub const RTZ: u32 = 1;
pub const RDN: u32 = 2;
pub const RUP: u32 = 3;
pub const RMM: u32 = 4;

#[derive(Clone, Copy)]
pub struct Fmt {
    /// explicit mantissa bits
    pub mb: u32,
    /// exponent bits
    pub eb: u32,
}
pub const F32: Fmt = Fmt { mb: 23, eb: 8 };
pub const F64: Fmt = Fmt { mb: 52, eb: 11 };

impl Fmt {
    #[inline]
    const fn bias(self) -> i32 {
        (1 << (self.eb - 1)) - 1
    }
    #[inline]
    const fn sign_bit(self) -> u64 {
        1 << (self.mb + self.eb)
    }
    #[inline]
    const fn exp_mask(self) -> u64 {
        ((1 << self.eb) - 1) << self.mb
    }
    #[inline]
    const fn man_mask(self) -> u64 {
        (1 << self.mb) - 1
    }
    #[inline]
    pub const fn qnan(self) -> u64 {
        self.exp_mask() | (1 << (self.mb - 1))
    }
    #[inline]
    const fn inf(self, sign: bool) -> u64 {
        self.exp_mask() | if sign { self.sign_bit() } else { 0 }
    }
    #[inline]
    const fn zero(self, sign: bool) -> u64 {
        if sign {
            self.sign_bit()
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Zero,
    Num,
    Inf,
    QNan,
    SNan,
}

/// value = (-1)^sign * sig / 2^63 * 2^exp, with bit 63 of sig set for `Num`.
#[derive(Clone, Copy)]
struct Un {
    class: Class,
    sign: bool,
    exp: i32,
    sig: u64,
}
impl Un {
    fn nan(&self) -> bool {
        matches!(self.class, Class::QNan | Class::SNan)
    }
}

fn unpack(f: Fmt, v: u64) -> Un {
    let sign = v & f.sign_bit() != 0;
    let e = ((v & f.exp_mask()) >> f.mb) as i32;
    let m = v & f.man_mask();
    let emax = (1 << f.eb) - 1;
    if e == emax {
        let class = if m == 0 {
            Class::Inf
        } else if m >> (f.mb - 1) != 0 {
            Class::QNan
        } else {
            Class::SNan
        };
        return Un { class, sign, exp: 0, sig: 0 };
    }
    if e == 0 {
        if m == 0 {
            return Un { class: Class::Zero, sign, exp: 0, sig: 0 };
        }
        let lz = m.leading_zeros() as i32;
        // m * 2^(1-bias-mb)
        return Un {
            class: Class::Num,
            sign,
            exp: 1 - f.bias() - f.mb as i32 + 63 - lz,
            sig: m << lz,
        };
    }
    Un {
        class: Class::Num,
        sign,
        exp: e - f.bias(),
        sig: (m | (1 << f.mb)) << (63 - f.mb),
    }
}

/// Drops the low `sh` bits of `sig` rounding per `rm`. Returns (q, inexact).
#[inline]
fn round_shift(sig: u64, sh: u32, sign: bool, rm: u32) -> (u64, bool) {
    if sh == 0 {
        return (sig, false);
    }
    let (q, rem, half) = if sh < 64 {
        (sig >> sh, sig & ((1u64 << sh) - 1), 1u64 << (sh - 1))
    } else if sh == 64 {
        (0, sig, 1u64 << 63)
    } else {
        // everything is far below the half point
        (0, (sig != 0) as u64, 2)
    };
    let up = match rm {
        RNE => rem > half || (rem == half && q & 1 == 1),
        RTZ => false,
        RDN => sign && rem != 0,
        RUP => !sign && rem != 0,
        _ => rem >= half,
    };
    (q + up as u64, rem != 0)
}

/// Rounds a normalised value (bit 63 set, bit 0 sticky) into format `f`.
fn round_pack(f: Fmt, sign: bool, exp: i32, sig: u64, rm: u32, fl: &mut u32) -> u64 {
    debug_assert!(sig >> 63 == 1);
    let sh = 63 - f.mb;
    let emin = 1 - f.bias();
    let s = if sign { f.sign_bit() } else { 0 };
    if exp < emin {
        // Tininess is detected after rounding with unbounded exponent.
        let tiny = exp < emin - 1 || {
            let (q, _) = round_shift(sig, sh, sign, rm);
            q >> (f.mb + 1) == 0
        };
        let d = (emin - exp) as u32;
        let (q, inexact) = round_shift(sig, sh.saturating_add(d).min(1000), sign, rm);
        if inexact {
            *fl |= NX;
            if tiny {
                *fl |= UF;
            }
        }
        // a carry into the hidden bit naturally produces the minimum normal
        return s | q;
    }
    let (mut q, inexact) = round_shift(sig, sh, sign, rm);
    let mut e = exp;
    if q >> (f.mb + 1) != 0 {
        q >>= 1;
        e += 1;
    }
    if e > f.bias() {
        *fl |= OF | NX;
        let to_inf = match rm {
            RNE | RMM => true,
            RTZ => false,
            RDN => sign,
            _ => !sign,
        };
        return if to_inf { f.inf(sign) } else { s | (f.exp_mask() - 1) };
    }
    if inexact {
        *fl |= NX;
    }
    s | (((e + f.bias()) as u64) << f.mb) | (q & f.man_mask())
}

#[inline]
fn jam(v: u128) -> u64 {
    (v >> 64) as u64 | (v as u64 != 0) as u64
}

/// Rounds an arbitrary non-zero 128-bit significand: value = sig/2^127 * 2^exp.
fn round_pack128(f: Fmt, sign: bool, exp: i32, sig: u128, rm: u32, fl: &mut u32) -> u64 {
    let lz = sig.leading_zeros();
    round_pack(f, sign, exp - lz as i32, jam(sig << lz), rm, fl)
}

fn nan2(f: Fmt, a: &Un, b: &Un, fl: &mut u32) -> u64 {
    if a.class == Class::SNan || b.class == Class::SNan {
        *fl |= NV;
    }
    f.qnan()
}

/// Adds two values given as 128-bit significands with bit 126 as the lead.
fn add_mag(
    f: Fmt,
    (sa, ea, ma): (bool, i32, u128),
    (sb, eb, mb): (bool, i32, u128),
    rm: u32,
    fl: &mut u32,
) -> u64 {
    let ((sa, ea, ma), (sb, eb, mut mb)) = if ea > eb || (ea == eb && ma >= mb) {
        ((sa, ea, ma), (sb, eb, mb))
    } else {
        ((sb, eb, mb), (sa, ea, ma))
    };
    let d = (ea - eb) as u32;
    if d >= 127 {
        mb = 1;
    } else if d > 0 {
        let lost = mb & ((1u128 << d) - 1) != 0;
        mb = (mb >> d) | lost as u128;
    }
    let m = if sa == sb { ma + mb } else { ma - mb };
    if m == 0 {
        return f.zero(rm == RDN);
    }
    // bit 126 is 2^ea, so bit 127 is 2^(ea+1)
    round_pack128(f, sa, ea + 1, m, rm, fl)
}

pub fn add(f: Fmt, a: u64, b: u64, rm: u32, fl: &mut u32) -> u64 {
    let (x, y) = (unpack(f, a), unpack(f, b));
    if x.nan() || y.nan() {
        return nan2(f, &x, &y, fl);
    }
    match (x.class, y.class) {
        (Class::Inf, Class::Inf) => {
            if x.sign != y.sign {
                *fl |= NV;
                f.qnan()
            } else {
                a
            }
        }
        (Class::Inf, _) => a,
        (_, Class::Inf) => b,
        (Class::Zero, Class::Zero) => {
            if x.sign == y.sign {
                a
            } else {
                f.zero(rm == RDN)
            }
        }
        (Class::Zero, _) => b,
        (_, Class::Zero) => a,
        _ => add_mag(
            f,
            (x.sign, x.exp, (x.sig as u128) << 63),
            (y.sign, y.exp, (y.sig as u128) << 63),
            rm,
            fl,
        ),
    }
}

pub fn sub(f: Fmt, a: u64, b: u64, rm: u32, fl: &mut u32) -> u64 {
    // NaN payloads are never propagated, so flipping the sign is safe
    add(f, a, b ^ f.sign_bit(), rm, fl)
}

pub fn mul(f: Fmt, a: u64, b: u64, rm: u32, fl: &mut u32) -> u64 {
    let (x, y) = (unpack(f, a), unpack(f, b));
    if x.nan() || y.nan() {
        return nan2(f, &x, &y, fl);
    }
    let sign = x.sign ^ y.sign;
    match (x.class, y.class) {
        (Class::Inf, Class::Zero) | (Class::Zero, Class::Inf) => {
            *fl |= NV;
            f.qnan()
        }
        (Class::Inf, _) | (_, Class::Inf) => f.inf(sign),
        (Class::Zero, _) | (_, Class::Zero) => f.zero(sign),
        _ => round_pack128(f, sign, x.exp + y.exp + 1, x.sig as u128 * y.sig as u128, rm, fl),
    }
}

/// a * b + c with a single rounding.
pub fn fma(f: Fmt, a: u64, b: u64, c: u64, rm: u32, fl: &mut u32) -> u64 {
    let (x, y, z) = (unpack(f, a), unpack(f, b), unpack(f, c));
    let inf_zero = matches!(
        (x.class, y.class),
        (Class::Inf, Class::Zero) | (Class::Zero, Class::Inf)
    );
    if x.nan() || y.nan() || z.nan() || inf_zero {
        if inf_zero || [x, y, z].iter().any(|u| u.class == Class::SNan) {
            *fl |= NV;
        }
        return f.qnan();
    }
    let sign = x.sign ^ y.sign;
    if x.class == Class::Inf || y.class == Class::Inf {
        if z.class == Class::Inf && z.sign != sign {
            *fl |= NV;
            return f.qnan();
        }
        return f.inf(sign);
    }
    if z.class == Class::Inf {
        return c;
    }
    if x.class == Class::Zero || y.class == Class::Zero {
        if z.class == Class::Zero {
            return if z.sign == sign { c } else { f.zero(rm == RDN) };
        }
        return c;
    }
    let mut p = x.sig as u128 * y.sig as u128; // lead at bit 126 or 127
    let mut pe = x.exp + y.exp;
    if p >> 127 != 0 {
        // the operands have at least 11 trailing zeros each: no bits are lost
        p >>= 1;
        pe += 1;
    }
    if z.class == Class::Zero {
        return round_pack128(f, sign, pe + 1, p, rm, fl);
    }
    add_mag(f, (sign, pe, p), (z.sign, z.exp, (z.sig as u128) << 63), rm, fl)
}

pub fn div(f: Fmt, a: u64, b: u64, rm: u32, fl: &mut u32) -> u64 {
    let (x, y) = (unpack(f, a), unpack(f, b));
    if x.nan() || y.nan() {
        return nan2(f, &x, &y, fl);
    }
    let sign = x.sign ^ y.sign;
    match (x.class, y.class) {
        (Class::Inf, Class::Inf) | (Class::Zero, Class::Zero) => {
            *fl |= NV;
            f.qnan()
        }
        (Class::Inf, _) => f.inf(sign),
        (_, Class::Inf) | (Class::Zero, _) => f.zero(sign),
        (_, Class::Zero) => {
            *fl |= DZ;
            f.inf(sign)
        }
        _ => {
            let n = (x.sig as u128) << 63;
            let d = y.sig as u128;
            let (q, r) = ((n / d) as u64, n % d);
            // q is in (2^62, 2^64); bit 63 has weight 2^(ex-ey)
            let lz = q.leading_zeros();
            round_pack(f, sign, x.exp - y.exp - lz as i32, (q << lz) | (r != 0) as u64, rm, fl)
        }
    }
}

pub fn sqrt(f: Fmt, a: u64, rm: u32, fl: &mut u32) -> u64 {
    let x = unpack(f, a);
    match x.class {
        Class::SNan => {
            *fl |= NV;
            f.qnan()
        }
        Class::QNan => f.qnan(),
        Class::Zero => a,
        _ if x.sign => {
            *fl |= NV;
            f.qnan()
        }
        Class::Inf => a,
        Class::Num => {
            let odd = x.exp & 1;
            let m = (x.sig as u128) << (63 + odd);
            let mut root: u64 = 0;
            for bit in (0..64).rev() {
                let t = root | (1u64 << bit);
                if t as u128 * t as u128 <= m {
                    root = t;
                }
            }
            let sticky = (root as u128 * root as u128 != m) as u64;
            round_pack(f, false, (x.exp - odd) / 2, root | sticky, rm, fl)
        }
    }
}

/// Float to integer. `bits` is 32 or 64. The result is sign-extended for 32.
pub fn to_int(f: Fmt, a: u64, signed: bool, bits: u32, rm: u32, fl: &mut u32) -> u64 {
    let x = unpack(f, a);
    let (min, max): (i128, i128) = if signed {
        (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    } else {
        (0, (1i128 << bits) - 1)
    };
    let ext = |v: i128| if bits == 32 { v as i32 as i64 as u64 } else { v as u64 };
    match x.class {
        Class::Zero => 0,
        Class::QNan | Class::SNan => {
            *fl |= NV;
            ext(max)
        }
        Class::Inf => {
            *fl |= NV;
            ext(if x.sign { min } else { max })
        }
        Class::Num => {
            if x.exp > 64 {
                *fl |= NV;
                return ext(if x.sign { min } else { max });
            }
            let (q, inexact) = if x.exp >= 63 {
                ((x.sig as u128) << (x.exp - 63), false)
            } else {
                let (q, i) = round_shift(x.sig, ((63 - x.exp) as u32).min(1000), x.sign, rm);
                (q as u128, i)
            };
            let v = if x.sign { -(q as i128) } else { q as i128 };
            if v < min || v > max {
                *fl |= NV;
                return ext(if x.sign { min } else { max });
            }
            if inexact {
                *fl |= NX;
            }
            ext(v)
        }
    }
}

pub fn from_int(f: Fmt, v: u64, signed: bool, rm: u32, fl: &mut u32) -> u64 {
    if v == 0 {
        return 0;
    }
    let sign = signed && (v as i64) < 0;
    let m = if sign { v.wrapping_neg() } else { v };
    let lz = m.leading_zeros();
    round_pack(f, sign, 63 - lz as i32, m << lz, rm, fl)
}

pub fn convert(from: Fmt, to: Fmt, a: u64, rm: u32, fl: &mut u32) -> u64 {
    let x = unpack(from, a);
    match x.class {
        Class::SNan => {
            *fl |= NV;
            to.qnan()
        }
        Class::QNan => to.qnan(),
        Class::Inf => to.inf(x.sign),
        Class::Zero => to.zero(x.sign),
        Class::Num => round_pack(to, x.sign, x.exp, x.sig, rm, fl),
    }
}

fn is_nan(f: Fmt, v: u64) -> bool {
    v & !f.sign_bit() > f.exp_mask()
}
fn is_snan(f: Fmt, v: u64) -> bool {
    is_nan(f, v) && v >> (f.mb - 1) & 1 == 0
}

/// Total order key for non-NaN values where -0 == +0 must be handled apart.
fn less(f: Fmt, a: u64, b: u64) -> bool {
    let (sa, sb) = (a & f.sign_bit() != 0, b & f.sign_bit() != 0);
    if (a | b) & !f.sign_bit() == 0 {
        return false;
    }
    match (sa, sb) {
        (true, false) => true,
        (false, true) => false,
        (false, false) => a < b,
        (true, true) => a > b,
    }
}

pub fn eq(f: Fmt, a: u64, b: u64, fl: &mut u32) -> bool {
    if is_nan(f, a) || is_nan(f, b) {
        if is_snan(f, a) || is_snan(f, b) {
            *fl |= NV;
        }
        return false;
    }
    a == b || (a | b) & !f.sign_bit() == 0
}
pub fn lt(f: Fmt, a: u64, b: u64, fl: &mut u32) -> bool {
    if is_nan(f, a) || is_nan(f, b) {
        *fl |= NV;
        return false;
    }
    less(f, a, b)
}
pub fn le(f: Fmt, a: u64, b: u64, fl: &mut u32) -> bool {
    if is_nan(f, a) || is_nan(f, b) {
        *fl |= NV;
        return false;
    }
    !less(f, b, a)
}
pub fn minmax(f: Fmt, a: u64, b: u64, max: bool, fl: &mut u32) -> u64 {
    if is_snan(f, a) || is_snan(f, b) {
        *fl |= NV;
    }
    match (is_nan(f, a), is_nan(f, b)) {
        (true, true) => return f.qnan(),
        (true, false) => return b,
        (false, true) => return a,
        _ => {}
    }
    // -0 is smaller than +0 here
    let a_less = if (a | b) & !f.sign_bit() == 0 {
        a & f.sign_bit() != 0
    } else {
        less(f, a, b)
    };
    if a_less != max {
        a
    } else {
        b
    }
}

pub fn classify(f: Fmt, v: u64) -> u64 {
    let neg = v & f.sign_bit() != 0;
    let e = v & f.exp_mask();
    let m = v & f.man_mask();
    let bit = if e == f.exp_mask() {
        if m != 0 {
            return if is_snan(f, v) { 1 << 8 } else { 1 << 9 };
        }
        if neg { 0 } else { 7 }
    } else if e != 0 {
        if neg { 1 } else { 6 }
    } else if m != 0 {
        if neg { 2 } else { 5 }
    } else if neg {
        3
    } else {
        4
    };
    1 << bit
}

/// True when a host result needs no flag other than an already-sticky NX:
/// it is finite, normal and strictly above the underflow boundary. Any NaN,
/// infinite or zero-divisor operand yields a result that fails this test.
#[inline(always)]
pub fn plain64(r: f64) -> bool {
    let a = r.abs();
    a > f64::MIN_POSITIVE && a <= f64::MAX
}
#[inline(always)]
pub fn plain32(r: f32) -> bool {
    let a = r.abs();
    a > f32::MIN_POSITIVE && a <= f32::MAX
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// Values biased towards interesting exponents and mantissas.
        fn f64(&mut self) -> u64 {
            let r = self.next();
            let s = self.next();
            match s % 16 {
                0 => r & (1 << 63),
                1 => r | 0x7ff0 << 48,
                2 => (r & (1 << 63)) | 0x7ff0 << 48,
                3 => r & 0x800f_ffff_ffff_ffff,
                4..=9 => (r & 0x800f_ffff_ffff_ffff) | ((1023 - 30 + (s >> 8) % 60) << 52),
                10 => (r & 0x8000_0000_0000_0003) | ((1023 - 2 + (s >> 8) % 60) << 52),
                _ => r,
            }
        }
        fn f32(&mut self) -> u64 {
            let r = self.next() & 0xffff_ffff;
            let s = self.next();
            match s % 16 {
                0 => r & (1 << 31),
                1 => r | 0x7f80_0000,
                2 => (r & (1 << 31)) | 0x7f80_0000,
                3 => r & 0x807f_ffff,
                4..=9 => (r & 0x807f_ffff) | ((127 - 15 + (s >> 8) % 30) << 23),
                _ => r,
            }
        }
    }
    fn c64(r: f64) -> u64 {
        if r.is_nan() { F64.qnan() } else { r.to_bits() }
    }
    fn c32(r: f32) -> u64 {
        if r.is_nan() { F32.qnan() } else { r.to_bits() as u64 }
    }

    /// Sets the x86 rounding mode, runs the operation, returns (bits, flags).
    #[cfg(target_arch = "x86_64")]
    fn host(rm: u32, f: impl Fn() -> u64) -> (u64, u32) {
        use std::arch::asm;
        let rc = [0u32, 3, 1, 2][rm as usize];
        let csr: u32 = 0x1f80 | rc << 13;
        let mut old = 0u32;
        let mut out = 0u32;
        unsafe {
            asm!("stmxcsr [{}]", in(reg) &mut old);
            asm!("ldmxcsr [{}]", in(reg) &csr);
        }
        let r = std::hint::black_box(f());
        unsafe {
            asm!("stmxcsr [{}]", in(reg) &mut out);
            asm!("ldmxcsr [{}]", in(reg) &old);
        }
        // x86: IE=0 DE=1 ZE=2 OE=3 UE=4 PE=5
        let mut fl = 0;
        for (x, y) in [(0, NV), (2, DZ), (3, OF), (4, UF), (5, NX)] {
            if out >> x & 1 != 0 {
                fl |= y;
            }
        }
        (r, fl)
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn matches_hardware() {
        use std::arch::x86_64::*;
        use std::hint::black_box as bb;
        assert!(is_x86_feature_detected!("fma"));
        #[target_feature(enable = "fma")]
        unsafe fn fma64(a: f64, b: f64, c: f64) -> f64 {
            _mm_cvtsd_f64(_mm_fmadd_sd(_mm_set_sd(a), _mm_set_sd(b), _mm_set_sd(c)))
        }
        #[target_feature(enable = "fma")]
        unsafe fn fma32(a: f32, b: f32, c: f32) -> f32 {
            _mm_cvtss_f32(_mm_fmadd_ss(_mm_set_ss(a), _mm_set_ss(b), _mm_set_ss(c)))
        }
        let mut r = Rng(0x1234_5678_9abc_def1);
        for i in 0..1_500_000u32 {
            let rm = i % 4;
            let (a, b, c) = (r.f64(), r.f64(), r.f64());
            let (x, y, z) = (f64::from_bits(a), f64::from_bits(b), f64::from_bits(c));
            let chk = |name: &str, got: u64, fl: u32, (want, wfl): (u64, u32)| {
                assert_eq!(
                    (got, fl),
                    (want, wfl),
                    "{name} rm={rm} a={a:x} b={b:x} c={c:x} got {got:x} want {want:x}"
                );
            };
            macro_rules! t {
                ($n:expr, |$fl:ident| $soft:expr, $hard:expr) => {{
                    let mut f = 0;
                    let got = { let $fl = &mut f; $soft };
                    chk($n, got, f, host(rm, || $hard));
                }};
            }
            t!("add", |f| add(F64, a, b, rm, f), c64(bb(x) + bb(y)));
            t!("sub", |f| sub(F64, a, b, rm, f), c64(bb(x) - bb(y)));
            t!("mul", |f| mul(F64, a, b, rm, f), c64(bb(x) * bb(y)));
            t!("div", |f| div(F64, a, b, rm, f), c64(bb(x) / bb(y)));
            t!("sqrt", |f| sqrt(F64, a, rm, f), c64(unsafe {
                _mm_cvtsd_f64(_mm_sqrt_sd(_mm_set_sd(0.0), _mm_set_sd(bb(x)))) }));
            // RISC-V requires NV for inf*0+qNaN; x86 leaves it clear there.
            let isa_differs = |p: bool, q: bool, r: bool| (p || q) && r;
            if !isa_differs(x.is_infinite() && y == 0.0, x == 0.0 && y.is_infinite(), z.is_nan()) {
            t!("fma", |f| fma(F64, a, b, c, rm, f), c64(unsafe { fma64(bb(x), bb(y), bb(z)) }));
            }
            t!("d2s", |f| convert(F64, F32, a, rm, f), c32(bb(x) as f32));
            t!("l2d", |f| from_int(F64, a, true, rm, f), c64(bb(a) as i64 as f64));
            t!("l2s", |f| from_int(F32, a, true, rm, f), c32(bb(a) as i64 as f32));

            let (a, b, c) = (r.f32(), r.f32(), r.f32());
            let g = |v: u64| f32::from_bits(v as u32);
            let (x, y, z) = (g(a), g(b), g(c));
            let chk = |name: &str, got: u64, fl: u32, (want, wfl): (u64, u32)| {
                assert_eq!(
                    (got, fl),
                    (want, wfl),
                    "{name} rm={rm} a={a:x} b={b:x} c={c:x} got {got:x} want {want:x}"
                );
            };
            macro_rules! t {
                ($n:expr, |$fl:ident| $soft:expr, $hard:expr) => {{
                    let mut f = 0;
                    let got = { let $fl = &mut f; $soft };
                    chk($n, got, f, host(rm, || $hard));
                }};
            }
            t!("adds", |f| add(F32, a, b, rm, f), c32(bb(x) + bb(y)));
            t!("subs", |f| sub(F32, a, b, rm, f), c32(bb(x) - bb(y)));
            t!("muls", |f| mul(F32, a, b, rm, f), c32(bb(x) * bb(y)));
            t!("divs", |f| div(F32, a, b, rm, f), c32(bb(x) / bb(y)));
            if !isa_differs(x.is_infinite() && y == 0.0, x == 0.0 && y.is_infinite(), z.is_nan()) {
            t!("fmas", |f| fma(F32, a, b, c, rm, f), c32(unsafe { fma32(bb(x), bb(y), bb(z)) }));
            }
            t!("s2d", |f| convert(F32, F64, a, rm, f), c64(bb(x) as f64));
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn to_int_matches_hardware() {
        use std::arch::x86_64::*;
        let mut r = Rng(0xdead_beef_cafe_f00d);
        for i in 0..2_000_000u32 {
            let rm = i % 4;
            let a = r.f64();
            let x = f64::from_bits(a);
            let mut fl = 0;
            let got = to_int(F64, a, true, 64, rm, &mut fl);
            let (want, wfl) =
                host(rm, || unsafe { _mm_cvtsd_si64(_mm_set_sd(std::hint::black_box(x))) as u64 });
            assert_eq!(fl, wfl, "a={a:x} rm={rm}");
            if fl & NV == 0 {
                assert_eq!(got, want, "a={a:x} rm={rm}");
            } else {
                assert_eq!(got, if x < 0.0 { 1 << 63 } else { i64::MAX as u64 });
            }
        }
    }
}
