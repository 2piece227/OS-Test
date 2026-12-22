//! Instruction decoding. Compressed instructions are first expanded to their
//! 32-bit equivalent, so everything after this module sees one encoding.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Op {
    /// slot not decoded yet
    Undec = 0,
    /// 32-bit instruction that straddles a page boundary
    Cross,
    Illegal,
    Nop,
    Lui, Auipc, Jal, J, Jalr,
    Beq, Bne, Blt, Bge, Bltu, Bgeu,
    Lb, Lh, Lw, Ld, Lbu, Lhu, Lwu,
    Sb, Sh, Sw, Sd,
    Addi, Slti, Sltiu, Xori, Ori, Andi, Slli, Srli, Srai,
    Addiw, Slliw, Srliw, Sraiw,
    Add, Sub, Sll, Slt, Sltu, Xor, Srl, Sra, Or, And,
    Addw, Subw, Sllw, Srlw, Sraw,
    Mul, Mulh, Mulhsu, Mulhu, Div, Divu, Rem, Remu,
    Mulw, Divw, Divuw, Remw, Remuw,
    Mv, Li,
    FenceI, Ecall, Ebreak, Sret, Mret, Wfi, SfenceVma,
    Csrrw, Csrrs, Csrrc, Csrrwi, Csrrsi, Csrrci,
    LrW, LrD, ScW, ScD,
    AmoswapW, AmoaddW, AmoxorW, AmoandW, AmoorW, AmominW, AmomaxW, AmominuW, AmomaxuW,
    AmoswapD, AmoaddD, AmoxorD, AmoandD, AmoorD, AmominD, AmomaxD, AmominuD, AmomaxuD,
    Flw, Fld, Fsw, Fsd,
    FaddS, FsubS, FmulS, FdivS,
    FaddD, FsubD, FmulD, FdivD,
    /// any other floating point instruction; `imm` holds the raw encoding
    Fp,
}

/// `rd` is 32 (a scratch register) when an integer destination is x0.
/// `rs2` carries bit 7 when the instruction is 4 bytes long.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Decoded {
    pub op: Op,
    pub rd: u8,
    pub rs1: u8,
    pub rs2: u8,
    pub imm: i32,
}
pub const LEN4: u8 = 0x80;
pub const UNDEC: Decoded = Decoded { op: Op::Undec, rd: 0, rs1: 0, rs2: 0, imm: 0 };

impl Decoded {
    /// Length in halfwords.
    #[inline(always)]
    pub fn hw(self) -> usize {
        1 + (self.rs2 >> 7) as usize
    }
}

#[inline]
fn bits(v: u32, hi: u32, lo: u32) -> u32 {
    (v >> lo) & ((1 << (hi - lo + 1)) - 1)
}

pub fn decode(raw: u32) -> Decoded {
    if raw & 3 != 3 {
        let half = raw & 0xffff;
        let x = expand(half);
        return match x {
            Some(e) => {
                let mut d = decode32(e);
                if d.op == Op::Illegal {
                    d.imm = half as i32;
                }
                d.rs2 &= !LEN4;
                d
            }
            None => Decoded { op: Op::Illegal, rd: 0, rs1: 0, rs2: 0, imm: half as i32 },
        };
    }
    decode32(raw)
}

fn decode32(i: u32) -> Decoded {
    use Op::*;
    let rd = bits(i, 11, 7) as u8;
    let rs1 = bits(i, 19, 15) as u8;
    let rs2 = bits(i, 24, 20) as u8;
    let f3 = bits(i, 14, 12);
    let f7 = bits(i, 31, 25);
    let imm_i = (i as i32) >> 20;
    let imm_s = ((i as i32) >> 25 << 5) | rd as i32;
    let imm_b = ((i as i32) >> 31 << 12)
        | (bits(i, 7, 7) << 11) as i32
        | (bits(i, 30, 25) << 5) as i32
        | (bits(i, 11, 8) << 1) as i32;
    let imm_u = (i & 0xffff_f000) as i32;
    let imm_j = ((i as i32) >> 31 << 20)
        | (i & 0xff000) as i32
        | (bits(i, 20, 20) << 11) as i32
        | (bits(i, 30, 21) << 1) as i32;
    let xd = if rd == 0 { 32 } else { rd };
    let mk = |op: Op, rd: u8, imm: i32| Decoded { op, rd, rs1, rs2: rs2 | LEN4, imm };
    let ill = mk(Illegal, 0, i as i32);
    // register-writing op without side effects
    let alu = |op: Op, imm: i32| if rd == 0 { mk(Nop, 32, 0) } else { mk(op, rd, imm) };

    match i & 0x7f {
        0x37 => alu(Lui, imm_u),
        0x17 => alu(Auipc, imm_u),
        0x6f => mk(if rd == 0 { J } else { Jal }, xd, imm_j),
        0x67 if f3 == 0 => mk(Jalr, xd, imm_i),
        0x63 => match f3 {
            0 => mk(Beq, 0, imm_b),
            1 => mk(Bne, 0, imm_b),
            4 => mk(Blt, 0, imm_b),
            5 => mk(Bge, 0, imm_b),
            6 => mk(Bltu, 0, imm_b),
            7 => mk(Bgeu, 0, imm_b),
            _ => ill,
        },
        0x03 => {
            let op = [Lb, Lh, Lw, Ld, Lbu, Lhu, Lwu, Illegal][f3 as usize];
            if op == Illegal { ill } else { mk(op, xd, imm_i) }
        }
        0x23 => match f3 {
            0 => mk(Sb, 0, imm_s),
            1 => mk(Sh, 0, imm_s),
            2 => mk(Sw, 0, imm_s),
            3 => mk(Sd, 0, imm_s),
            _ => ill,
        },
        0x13 => {
            let sh = imm_i & 63;
            match f3 {
                0 if rs1 == 0 => alu(Li, imm_i),
                0 if imm_i == 0 => alu(Mv, 0),
                0 => alu(Addi, imm_i),
                2 => alu(Slti, imm_i),
                3 => alu(Sltiu, imm_i),
                4 => alu(Xori, imm_i),
                6 => alu(Ori, imm_i),
                7 => alu(Andi, imm_i),
                1 if i >> 26 == 0 => alu(Slli, sh),
                5 if i >> 26 == 0 => alu(Srli, sh),
                5 if i >> 26 == 0x10 => alu(Srai, sh),
                _ => ill,
            }
        }
        0x1b => match (f3, f7) {
            (0, _) => alu(Addiw, imm_i),
            (1, 0) => alu(Slliw, rs2 as i32),
            (5, 0) => alu(Srliw, rs2 as i32),
            (5, 0x20) => alu(Sraiw, rs2 as i32),
            _ => ill,
        },
        0x33 => match (f7, f3) {
            (0, 0) if rs1 == 0 => {
                let mut d = alu(Mv, 0);
                d.rs1 = rs2;
                d
            }
            (0, 0) => alu(Add, 0),
            (0x20, 0) => alu(Sub, 0),
            (0, 1) => alu(Sll, 0),
            (0, 2) => alu(Slt, 0),
            (0, 3) => alu(Sltu, 0),
            (0, 4) => alu(Xor, 0),
            (0, 5) => alu(Srl, 0),
            (0x20, 5) => alu(Sra, 0),
            (0, 6) => alu(Or, 0),
            (0, 7) => alu(And, 0),
            (1, _) => alu([Mul, Mulh, Mulhsu, Mulhu, Div, Divu, Rem, Remu][f3 as usize], 0),
            _ => ill,
        },
        0x3b => match (f7, f3) {
            (0, 0) => alu(Addw, 0),
            (0x20, 0) => alu(Subw, 0),
            (0, 1) => alu(Sllw, 0),
            (0, 5) => alu(Srlw, 0),
            (0x20, 5) => alu(Sraw, 0),
            (1, 0) => alu(Mulw, 0),
            (1, 4) => alu(Divw, 0),
            (1, 5) => alu(Divuw, 0),
            (1, 6) => alu(Remw, 0),
            (1, 7) => alu(Remuw, 0),
            _ => ill,
        },
        0x0f => match f3 {
            0 => mk(Nop, 32, 0),
            1 => mk(FenceI, 0, 0),
            _ => ill,
        },
        0x73 => match f3 {
            0 => match i {
                0x0000_0073 => mk(Ecall, 0, 0),
                0x0010_0073 => mk(Ebreak, 0, 0),
                0x1020_0073 => mk(Sret, 0, i as i32),
                0x3020_0073 => mk(Mret, 0, i as i32),
                0x1050_0073 => mk(Wfi, 0, i as i32),
                _ if f7 == 9 && rd == 0 => mk(SfenceVma, 0, i as i32),
                _ => ill,
            },
            4 => ill,
            // imm keeps the raw encoding so that a failure can report it
            _ => {
                let op = [Illegal, Csrrw, Csrrs, Csrrc, Illegal, Csrrwi, Csrrsi, Csrrci];
                mk(op[f3 as usize], xd, i as i32)
            }
        },
        0x2f => {
            if f3 != 2 && f3 != 3 {
                return ill;
            }
            let d = f3 == 3;
            let p = |w: Op, dd: Op| mk(if d { dd } else { w }, xd, 0);
            match i >> 27 {
                2 if rs2 == 0 => p(LrW, LrD),
                3 => p(ScW, ScD),
                1 => p(AmoswapW, AmoswapD),
                0 => p(AmoaddW, AmoaddD),
                4 => p(AmoxorW, AmoxorD),
                12 => p(AmoandW, AmoandD),
                8 => p(AmoorW, AmoorD),
                16 => p(AmominW, AmominD),
                20 => p(AmomaxW, AmomaxD),
                24 => p(AmominuW, AmominuD),
                28 => p(AmomaxuW, AmomaxuD),
                _ => ill,
            }
        }
        0x07 => match f3 {
            2 => mk(Flw, rd, imm_i),
            3 => mk(Fld, rd, imm_i),
            _ => ill,
        },
        0x27 => match f3 {
            2 => mk(Fsw, 0, imm_s),
            3 => mk(Fsd, 0, imm_s),
            _ => ill,
        },
        // Fast forms exist only for the dynamic rounding mode, the one
        // compilers emit. Everything else goes through the generic path.
        0x53 if f3 == 7 && f7 <= 0x0d && f7 & 2 == 0 => {
            let op = match f7 {
                0x00 => FaddS,
                0x04 => FsubS,
                0x08 => FmulS,
                0x0c => FdivS,
                0x01 => FaddD,
                0x05 => FsubD,
                0x09 => FmulD,
                _ => FdivD,
            };
            mk(op, rd, i as i32)
        }
        0x43 | 0x47 | 0x4b | 0x4f | 0x53 => mk(Fp, xd, i as i32),
        _ => ill,
    }
}

/// Expands a 16-bit instruction (RV64C) to its 32-bit form.
fn expand(c: u32) -> Option<u32> {
    let f3 = bits(c, 15, 13);
    let r = bits(c, 11, 7);
    let r2 = bits(c, 6, 2);
    let rp1 = 8 + bits(c, 9, 7); // rs1'/rd'
    let rp2 = 8 + bits(c, 4, 2); // rs2'/rd'
    let b = |hi: u32, lo: u32, to: u32| bits(c, hi, lo) << to;
    let sx = |v: u32, n: u32| ((v << (32 - n)) as i32 >> (32 - n)) as u32;

    let itype = |imm: u32, rs1: u32, f3: u32, rd: u32, op: u32| {
        (imm & 0xfff) << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op
    };
    let rtype = |f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32| {
        f7 << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op
    };
    let stype = |imm: u32, rs2: u32, rs1: u32, f3: u32, op: u32| {
        bits(imm, 11, 5) << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | (imm & 31) << 7 | op
    };
    let btype = |imm: u32, rs1: u32, f3: u32| {
        bits(imm, 12, 12) << 31
            | bits(imm, 10, 5) << 25
            | rs1 << 15
            | f3 << 12
            | bits(imm, 4, 1) << 8
            | bits(imm, 11, 11) << 7
            | 0x63
    };
    let imm6 = sx(b(12, 12, 5) | b(6, 2, 0), 6);
    let shamt = b(12, 12, 5) | b(6, 2, 0);
    let lw_imm = b(5, 5, 6) | b(12, 10, 3) | b(6, 6, 2);
    let ld_imm = b(6, 5, 6) | b(12, 10, 3);

    Some(match (c & 3, f3) {
        (0, 0) => {
            let imm = b(10, 7, 6) | b(12, 11, 4) | b(5, 5, 3) | b(6, 6, 2);
            if imm == 0 {
                return None;
            }
            itype(imm, 2, 0, rp2, 0x13)
        }
        (0, 1) => itype(ld_imm, rp1, 3, rp2, 0x07),
        (0, 2) => itype(lw_imm, rp1, 2, rp2, 0x03),
        (0, 3) => itype(ld_imm, rp1, 3, rp2, 0x03),
        (0, 5) => stype(ld_imm, rp2, rp1, 3, 0x27),
        (0, 6) => stype(lw_imm, rp2, rp1, 2, 0x23),
        (0, 7) => stype(ld_imm, rp2, rp1, 3, 0x23),
        (1, 0) => itype(imm6, r, 0, r, 0x13),
        (1, 1) => {
            if r == 0 {
                return None;
            }
            itype(imm6, r, 0, r, 0x1b)
        }
        (1, 2) => itype(imm6, 0, 0, r, 0x13),
        (1, 3) => {
            if r == 2 {
                let imm = sx(
                    b(12, 12, 9) | b(4, 3, 7) | b(5, 5, 6) | b(2, 2, 5) | b(6, 6, 4),
                    10,
                );
                if imm == 0 {
                    return None;
                }
                itype(imm, 2, 0, 2, 0x13)
            } else {
                if imm6 == 0 {
                    return None;
                }
                imm6 << 12 | r << 7 | 0x37
            }
        }
        (1, 4) => match bits(c, 11, 10) {
            0 => itype(shamt, rp1, 5, rp1, 0x13),
            1 => itype(shamt | 0x400, rp1, 5, rp1, 0x13),
            2 => itype(imm6, rp1, 7, rp1, 0x13),
            _ => match (bits(c, 12, 12), bits(c, 6, 5)) {
                (0, 0) => rtype(0x20, rp2, rp1, 0, rp1, 0x33),
                (0, 1) => rtype(0, rp2, rp1, 4, rp1, 0x33),
                (0, 2) => rtype(0, rp2, rp1, 6, rp1, 0x33),
                (0, 3) => rtype(0, rp2, rp1, 7, rp1, 0x33),
                (1, 0) => rtype(0x20, rp2, rp1, 0, rp1, 0x3b),
                (1, 1) => rtype(0, rp2, rp1, 0, rp1, 0x3b),
                _ => return None,
            },
        },
        (1, 5) => {
            let imm = sx(
                b(12, 12, 11)
                    | b(8, 8, 10)
                    | b(10, 9, 8)
                    | b(6, 6, 7)
                    | b(7, 7, 6)
                    | b(2, 2, 5)
                    | b(11, 11, 4)
                    | b(5, 3, 1),
                12,
            );
            bits(imm, 20, 20) << 31
                | bits(imm, 10, 1) << 21
                | bits(imm, 11, 11) << 20
                | bits(imm, 19, 12) << 12
                | 0x6f
        }
        (1, 6) | (1, 7) => {
            let imm = sx(
                b(12, 12, 8) | b(6, 5, 6) | b(2, 2, 5) | b(11, 10, 3) | b(4, 3, 1),
                9,
            );
            btype(imm, rp1, f3 & 1)
        }
        (2, 0) => itype(shamt, r, 1, r, 0x13),
        (2, 1) => itype(b(4, 2, 6) | b(12, 12, 5) | b(6, 5, 3), 2, 3, r, 0x07),
        (2, 2) => {
            if r == 0 {
                return None;
            }
            itype(b(3, 2, 6) | b(12, 12, 5) | b(6, 4, 2), 2, 2, r, 0x03)
        }
        (2, 3) => {
            if r == 0 {
                return None;
            }
            itype(b(4, 2, 6) | b(12, 12, 5) | b(6, 5, 3), 2, 3, r, 0x03)
        }
        (2, 4) => match (bits(c, 12, 12), r, r2) {
            (0, 0, 0) => return None,
            (0, _, 0) => itype(0, r, 0, 0, 0x67),
            (0, _, _) => rtype(0, r2, 0, 0, r, 0x33),
            (_, 0, 0) => 0x0010_0073,
            (_, _, 0) => itype(0, r, 0, 1, 0x67),
            _ => rtype(0, r2, r, 0, r, 0x33),
        },
        (2, 5) => stype(b(9, 7, 6) | b(12, 10, 3), r2, 2, 3, 0x27),
        (2, 6) => stype(b(8, 7, 6) | b(12, 9, 2), r2, 2, 2, 0x23),
        (2, 7) => stype(b(9, 7, 6) | b(12, 10, 3), r2, 2, 3, 0x23),
        _ => return None,
    })
}
