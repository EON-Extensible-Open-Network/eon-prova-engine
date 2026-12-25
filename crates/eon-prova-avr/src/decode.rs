// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! Instruction words, taken apart once when they are written to the flash.

/// One form per way to execute it. Names as in the instruction set manual; `Inc` and `Dec` stand for
/// post-increment and pre-decrement, `Disp` for a displacement (0 for the plain form).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Op {
    Adc,
    Add,
    Adiw,
    And,
    Andi,
    Asr,
    Bclr,
    Bld,
    Brbc,
    Brbs,
    Bset,
    Bst,
    Call,
    Cbi,
    Com,
    Cp,
    Cpc,
    Cpi,
    Cpse,
    Dec,
    Eicall,
    Eijmp,
    Elpm,
    ElpmInc,
    Eor,
    Fmul,
    Fmuls,
    Fmulsu,
    Icall,
    Ijmp,
    In,
    Inc,
    Jmp,
    Lac,
    Las,
    Lat,
    Ldi,
    Lds,
    LdX,
    LdXInc,
    LdXDec,
    LdYInc,
    LdYDec,
    LdYDisp,
    LdZInc,
    LdZDec,
    LdZDisp,
    Lpm,
    LpmInc,
    Lsr,
    Mov,
    Movw,
    Mul,
    Muls,
    Mulsu,
    Neg,
    Nop,
    Or,
    Ori,
    Out,
    Pop,
    Push,
    Rcall,
    Ret,
    Reti,
    Rjmp,
    Ror,
    Sbc,
    Sbci,
    Sbi,
    Sbic,
    Sbis,
    Sbiw,
    Sbrc,
    Sbrs,
    Sleep,
    Spm,
    StX,
    StXInc,
    StXDec,
    StYInc,
    StYDec,
    StYDisp,
    StZInc,
    StZDec,
    StZDisp,
    Sts,
    Sub,
    Subi,
    Swap,
    Unknown,
    Wdr,
    Xch,
}

/// What `a` and `b` hold depends on the operation: in general `a` is the register that is changed and
/// `b` the other operand, already extended to its full width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inst {
    pub op: Op,
    pub a: u8,
    pub b: u16,
}

/// LDS, STS, CALL and JMP have an address in a second word.
pub(crate) const fn is_two_words(opcode: u16) -> bool {
    matches!(opcode & 0xfe0f, 0x9000 | 0x9200) || matches!(opcode & 0xfe0e, 0x940e | 0x940c)
}

#[allow(
    clippy::too_many_lines,
    reason = "a table; it is easier to compare with the manual in one piece"
)]
pub(crate) const fn decode(o: u16) -> Inst {
    // Operand fields, by the letters of the manual.
    let d5 = ((o & 0x1f0) >> 4) as u8; // ---- ---d dddd ----
    let r5 = (o & 0xf) | ((o & 0x200) >> 5); // ---- --r- ---- rrrr
    let d4 = ((o & 0xf0) >> 4) as u8 + 16;
    let k8 = (o & 0xf) | ((o & 0xf00) >> 4);
    let d3 = ((o & 0x70) >> 4) as u8 + 16;
    let r3 = (o & 7) + 16;
    let pair = 2 * ((o & 0x30) >> 4) as u8 + 24;
    let k6 = (o & 0xf) | ((o & 0xc0) >> 2);
    let q6 = (o & 7) | ((o & 0xc00) >> 7) | ((o & 0x2000) >> 8);
    let bit = 1 << (o & 7);
    let flag = 1 << ((o & 0x70) >> 4);
    let io5 = ((o & 0xf8) >> 3) + 32;
    let io6 = ((o & 0xf) | ((o & 0x600) >> 5)) + 32;
    let k7 = ((o & 0x1f8) >> 3).wrapping_sub(if o & 0x200 != 0 { 0x40 } else { 0 });
    let k12 = (o & 0x7ff).wrapping_sub(if o & 0x800 != 0 { 0x800 } else { 0 });
    let k22_high = ((o & 1) | ((o & 0x1f0) >> 3)) as u8;

    let (op, a, b) = match o {
        // Whole words first: none of them matches a pattern below that comes before it in avr8js.
        0x0000 => (Op::Nop, 0, 0),
        0x9409 => (Op::Ijmp, 0, 0),
        0x9419 => (Op::Eijmp, 0, 0),
        0x9508 => (Op::Ret, 0, 0),
        0x9509 => (Op::Icall, 0, 0),
        0x9518 => (Op::Reti, 0, 0),
        0x9519 => (Op::Eicall, 0, 0),
        0x9588 => (Op::Sleep, 0, 0),
        0x95a8 => (Op::Wdr, 0, 0),
        0x95c8 => (Op::Lpm, 0, 0),
        0x95d8 => (Op::Elpm, 0, 0),
        0x95e8 | 0x95f8 => (Op::Spm, 0, 0),
        _ => match o & 0xfc00 {
            0x0400 => (Op::Cpc, d5, r5),
            0x0800 => (Op::Sbc, d5, r5),
            0x0c00 => (Op::Add, d5, r5),
            0x1000 => (Op::Cpse, d5, r5),
            0x1400 => (Op::Cp, d5, r5),
            0x1800 => (Op::Sub, d5, r5),
            0x1c00 => (Op::Adc, d5, r5),
            0x2000 => (Op::And, d5, r5),
            0x2400 => (Op::Eor, d5, r5),
            0x2800 => (Op::Or, d5, r5),
            0x2c00 => (Op::Mov, d5, r5),
            0x9c00 => (Op::Mul, d5, r5),
            0xf000 => (Op::Brbs, bit, k7),
            0xf400 => (Op::Brbc, bit, k7),
            0x0000 => match o & 0xff00 {
                0x0100 => (Op::Movw, 2 * ((o & 0xf0) >> 4) as u8, 2 * (o & 0xf)),
                0x0200 => (Op::Muls, d4, (o & 0xf) + 16),
                0x0300 => match o & 0x88 {
                    0x00 => (Op::Mulsu, d3, r3),
                    0x08 => (Op::Fmul, d3, r3),
                    0x80 => (Op::Fmuls, d3, r3),
                    _ => (Op::Fmulsu, d3, r3),
                },
                _ => (Op::Unknown, 0, 0),
            },
            0xf800 | 0xfc00 => match o & 0xfe08 {
                0xf800 => (Op::Bld, d5, bit as u16),
                0xfa00 => (Op::Bst, d5, bit as u16),
                0xfc00 => (Op::Sbrc, d5, bit as u16),
                0xfe00 => (Op::Sbrs, d5, bit as u16),
                _ => (Op::Unknown, 0, 0),
            },
            0x9000 | 0x9400 | 0x9800 => match o & 0xff00 {
                0x9600 => (Op::Adiw, pair, k6),
                0x9700 => (Op::Sbiw, pair, k6),
                0x9800 => (Op::Cbi, bit, io5),
                0x9900 => (Op::Sbic, bit, io5),
                0x9a00 => (Op::Sbi, bit, io5),
                0x9b00 => (Op::Sbis, bit, io5),
                _ => match o & 0xfe0f {
                    0x9000 => (Op::Lds, d5, 0),
                    0x9001 => (Op::LdZInc, d5, 0),
                    0x9002 => (Op::LdZDec, d5, 0),
                    0x9004 => (Op::Lpm, d5, 0),
                    0x9005 => (Op::LpmInc, d5, 0),
                    0x9006 => (Op::Elpm, d5, 0),
                    0x9007 => (Op::ElpmInc, d5, 0),
                    0x9009 => (Op::LdYInc, d5, 0),
                    0x900a => (Op::LdYDec, d5, 0),
                    0x900c => (Op::LdX, d5, 0),
                    0x900d => (Op::LdXInc, d5, 0),
                    0x900e => (Op::LdXDec, d5, 0),
                    0x900f => (Op::Pop, d5, 0),
                    0x9200 => (Op::Sts, d5, 0),
                    0x9201 => (Op::StZInc, d5, 0),
                    0x9202 => (Op::StZDec, d5, 0),
                    0x9204 => (Op::Xch, d5, 0),
                    0x9205 => (Op::Las, d5, 0),
                    0x9206 => (Op::Lac, d5, 0),
                    0x9207 => (Op::Lat, d5, 0),
                    0x9209 => (Op::StYInc, d5, 0),
                    0x920a => (Op::StYDec, d5, 0),
                    0x920c => (Op::StX, d5, 0),
                    0x920d => (Op::StXInc, d5, 0),
                    0x920e => (Op::StXDec, d5, 0),
                    0x920f => (Op::Push, d5, 0),
                    0x9400 => (Op::Com, d5, 0),
                    0x9401 => (Op::Neg, d5, 0),
                    0x9402 => (Op::Swap, d5, 0),
                    0x9403 => (Op::Inc, d5, 0),
                    0x9405 => (Op::Asr, d5, 0),
                    0x9406 => (Op::Lsr, d5, 0),
                    0x9407 => (Op::Ror, d5, 0),
                    0x940a => (Op::Dec, d5, 0),
                    0x940c | 0x940d => (Op::Jmp, k22_high, 0),
                    0x940e | 0x940f => (Op::Call, k22_high, 0),
                    _ => match o & 0xff8f {
                        0x9408 => (Op::Bset, flag, 0),
                        0x9488 => (Op::Bclr, flag, 0),
                        _ => (Op::Unknown, 0, 0),
                    },
                },
            },
            _ => match o & 0xf000 {
                0x3000 => (Op::Cpi, d4, k8),
                0x4000 => (Op::Sbci, d4, k8),
                0x5000 => (Op::Subi, d4, k8),
                0x6000 => (Op::Ori, d4, k8),
                0x7000 => (Op::Andi, d4, k8),
                0x8000 | 0xa000 => match o & 0x0208 {
                    0x0000 => (Op::LdZDisp, d5, q6),
                    0x0008 => (Op::LdYDisp, d5, q6),
                    0x0200 => (Op::StZDisp, d5, q6),
                    _ => (Op::StYDisp, d5, q6),
                },
                0xb000 if o & 0x0800 == 0 => (Op::In, d5, io6),
                0xb000 => (Op::Out, d5, io6),
                0xc000 => (Op::Rjmp, 0, k12),
                0xd000 => (Op::Rcall, 0, k12),
                0xe000 => (Op::Ldi, d4, k8),
                _ => (Op::Unknown, 0, 0),
            },
        },
    };
    Inst { op, a, b }
}
