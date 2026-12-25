// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: 2020 Uri Shaked
// SPDX-FileCopyrightText: 2012 Michael Conrad Tadpol Tilstra

//! The instructions, ported from `OPTABLE` of avr8js' `assembler.ts`. The order in which
//! operands are checked is the original's, so that the same error comes first.

use std::collections::BTreeMap;

use crate::js;

/// What an instruction encodes to.
pub(crate) enum Code {
    Words(Vec<u16>),
    /// Waits for a label; the number of words it will take.
    Unresolved(usize),
}

impl Code {
    pub(crate) fn len(&self) -> usize {
        match self {
            Code::Words(words) => words.len(),
            Code::Unresolved(length) => *length,
        }
    }
}

type Operand<'a> = Option<&'a str>;
type Value = Result<u32, String>;

/// V8's message for a method call on a missing operand.
fn present<'a>(operand: Operand<'a>, method: &str) -> Result<&'a str, String> {
    operand.ok_or_else(|| {
        format!("TypeError: Cannot read properties of undefined (reading '{method}')")
    })
}

/// `[Rr](\d{1,2})`, anywhere in the operand, checked against the range.
fn register(operand: Operand, min: u32, max: u32) -> Value {
    let r = present(operand, "match")?;
    let number = r.as_bytes().windows(2).enumerate().find_map(|(i, w)| {
        (matches!(w[0], b'R' | b'r') && w[1].is_ascii_digit()).then(|| {
            let second = r.as_bytes().get(i + 2).filter(|c| c.is_ascii_digit());
            let first = u32::from(w[1] - b'0');
            second.map_or(first, |c| first * 10 + u32::from(c - b'0'))
        })
    });
    let d = number.ok_or_else(|| format!("Not a register: {r}"))?;
    if d < min || d > max {
        return Err(format!("Rd out of range: {min}<>{max}"));
    }
    Ok(d)
}

/// A destination register, shifted to where it is usually found.
fn dest(operand: Operand, min: u32, max: u32) -> Value {
    Ok((register(operand, min, max)? & 0x1f) << 4)
}

/// A source register, shifted to where it is usually found.
fn source(operand: Operand, min: u32, max: u32) -> Value {
    let d = register(operand, min, max)?;
    Ok((d & 0xf) | (((d >> 4) & 1) << 9))
}

fn rd(operand: Operand) -> Value {
    dest(operand, 0, 31)
}

fn rr(operand: Operand) -> Value {
    source(operand, 0, 31)
}

/// `r24`, `r26`, `r28` or `r30`, as `adiw` and `sbiw` take them.
fn pair(operand: Operand) -> Value {
    let a = present(operand, "match")?;
    let d = a.as_bytes().windows(3).find_map(|w| match w {
        [b'R' | b'r', b'2', b'4'] => Some(0),
        [b'R' | b'r', b'2', b'6'] => Some(1),
        [b'R' | b'r', b'2', b'8'] => Some(2),
        [b'R' | b'r', b'3', b'0'] => Some(3),
        _ => None,
    });
    d.map(|d| d << 4)
        .ok_or_else(|| "Rd must be 24, 26, 28, or 30".into())
}

fn in_range(d: f64, min: i32, max: i32) -> Result<i32, String> {
    if d.is_nan() {
        return Err("constant is not a number.".into());
    }
    if d < f64::from(min) || d > f64::from(max) {
        return Err(format!("[Ks] out of range: {min}<>{max}"));
    }
    Ok(d as i32)
}

/// A constant operand in `min..=max`, which must not be negative.
fn constant(operand: Operand, min: i32, max: i32) -> Value {
    Ok(in_range(js::parse_int(operand), min, max)? as u32)
}

/// An 8-bit immediate, spread over the two nibbles of the opcode.
fn immediate(operand: Operand) -> Value {
    let k = constant(operand, 0, 255)?;
    Ok(((k & 0xf0) << 4) | (k & 0xf))
}

/// A number, or else a label relative to `offset`. A number is taken as it is.
fn number_or_label(operand: Operand, labels: &BTreeMap<String, f64>, offset: f64) -> f64 {
    let d = js::parse_int(operand);
    if !d.is_nan() {
        return d;
    }
    operand
        .and_then(|name| labels.get(name))
        .map_or(f64::NAN, |address| address - offset)
}

/// Two's complement in `bits` bits. `+2^(bits-1)` passes, as in the original.
fn two_complement(r: i32, bits: u32) -> Value {
    if r.unsigned_abs() > 1 << (bits - 1) {
        return Err(format!("Not enough bits for number. ({r}, {bits})"));
    }
    Ok((r as u32) & (0xffff >> (16 - bits)))
}

/// The pointer operand of `ld` and `st`.
fn pointer(operand: Operand) -> Value {
    Ok(match operand {
        Some("X") => 0x900c,
        Some("X+") => 0x900d,
        Some("-X") => 0x900e,
        Some("Y") => 0x8008,
        Some("Y+") => 0x9009,
        Some("-Y") => 0x900a,
        Some("Z") => 0x8000,
        Some("Z+") => 0x9001,
        Some("-Z") => 0x9002,
        _ => return Err("Not -?[XYZ]\\+?".into()),
    })
}

/// The pointer with displacement of `ldd` and `std`: `([YZ])\+(\d+)`, anywhere.
fn displaced(operand: Operand) -> Value {
    let yzq = present(operand, "match")?;
    let found = yzq
        .as_bytes()
        .windows(3)
        .position(|w| matches!(w[0], b'Y' | b'Z') && w[1] == b'+' && w[2].is_ascii_digit());
    let at = found.ok_or("Invalid arguments")?;
    let mut r = 0x8000;
    if yzq.as_bytes().get(at) == Some(&b'Y') {
        r |= 0x8;
    }
    let q = js::parse_int(yzq.get(at + 2..));
    if q > 64.0 {
        return Err("q is out of range".into());
    }
    // 64 passes and encodes as 0.
    let q = q as u32;
    Ok(r | ((q & 0x20) << 8) | ((q & 0x18) << 7) | (q & 0x7))
}

// A `Result` so that it reads as the other arms of `encode` do.
#[allow(clippy::unnecessary_wraps)]
fn word(value: u32) -> Result<Code, String> {
    Ok(Code::Words(vec![value as u16]))
}

/// `brbs` and `brbc` with the status flag already known to be an operand.
fn branch(
    base: u32,
    flag: Operand,
    target: Operand,
    at: f64,
    labels: &BTreeMap<String, f64>,
) -> Result<Code, String> {
    let k = number_or_label(target, labels, at + 2.0);
    if k.is_nan() {
        return Ok(Code::Unresolved(1));
    }
    let r = base | constant(flag, 0, 7)?;
    let k = in_range(f64::from(js::to_int32(k) >> 1), -64, 63)?;
    word(r | (two_complement(k, 7)? << 3))
}

/// `rjmp` and `rcall`.
fn relative(
    base: u32,
    target: Operand,
    at: f64,
    labels: &BTreeMap<String, f64>,
) -> Result<Code, String> {
    let k = number_or_label(target, labels, at + 2.0);
    if k.is_nan() {
        return Ok(Code::Unresolved(1));
    }
    let k = in_range(f64::from(js::to_int32(k) >> 1), -2048, 2047)?;
    word(base | two_complement(k, 12)?)
}

/// `jmp` and `call`.
fn absolute(base: u32, target: Operand, labels: &BTreeMap<String, f64>) -> Result<Code, String> {
    let k = number_or_label(target, labels, 0.0);
    if k.is_nan() {
        return Ok(Code::Unresolved(2));
    }
    let k = in_range(k, 0, 0x40_0000)? >> 1;
    let high = ((k >> 16) & 0x3f) as u32;
    let first = base | ((high & 0x3e) << 3) | (high & 1);
    Ok(Code::Words(vec![first as u16, (k & 0xffff) as u16]))
}

/// `lpm` and `elpm`.
fn load_program(implied: u32, z: u32, a: Operand, b: Operand) -> Result<Code, String> {
    if a.is_none_or(str::is_empty) {
        return word(implied);
    }
    let r = 0x9000 | rd(a)?;
    match b {
        Some("Z") => word(r | z),
        Some("Z+") => word(r | z | 1),
        _ => Err("Bad operand".into()),
    }
}

fn z_first(a: Operand) -> Result<(), String> {
    if a == Some("Z") {
        Ok(())
    } else {
        Err("First Operand is not Z".into())
    }
}

/// Encodes one instruction. `at` is its byte address.
#[allow(clippy::too_many_lines)]
pub(crate) fn encode(
    mnemonic: &str,
    a: Operand,
    b: Operand,
    at: f64,
    labels: &BTreeMap<String, f64>,
) -> Result<Code, String> {
    let set = |flag| branch(0xf000, Some(flag), a, at, labels);
    let clear = |flag| branch(0xf400, Some(flag), a, at, labels);
    match mnemonic {
        "ADD" => word(0x0c00 | rd(a)? | rr(b)?),
        "ADC" => word(0x1c00 | rd(a)? | rr(b)?),
        "ADIW" | "SBIW" => {
            let base = if mnemonic == "ADIW" { 0x9600 } else { 0x9700 };
            let d = pair(a)?;
            let k = constant(b, 0, 63)?;
            word(base | d | ((k & 0x30) << 2) | (k & 0x0f))
        }
        "AND" => word(0x2000 | rd(a)? | rr(b)?),
        "ANDI" => word(0x7000 | (dest(a, 16, 31)? & 0xf0) | immediate(b)?),
        "ASR" => word(0x9405 | rd(a)?),
        "BCLR" => word(0x9488 | (constant(a, 0, 7)? << 4)),
        "BLD" => word(0xf800 | rd(a)? | constant(b, 0, 7)?),
        "BRBC" => branch(0xf400, a, b, at, labels),
        "BRBS" => branch(0xf000, a, b, at, labels),
        "BRCC" | "BRSH" => clear("0"),
        "BRCS" | "BRLO" => set("0"),
        "BREAK" => word(0x9598),
        "BREQ" => set("1"),
        "BRGE" => clear("4"),
        "BRHC" => clear("5"),
        "BRHS" => set("5"),
        "BRID" => clear("7"),
        "BRIE" => set("7"),
        "BRLT" => set("4"),
        "BRMI" => set("2"),
        "BRNE" => clear("1"),
        "BRPL" => clear("2"),
        "BRTC" => clear("6"),
        "BRTS" => set("6"),
        "BRVC" => clear("3"),
        "BRVS" => set("3"),
        "BSET" => word(0x9408 | (constant(a, 0, 7)? << 4)),
        "BST" => word(0xfa00 | rd(a)? | constant(b, 0, 7)?),
        "CALL" => absolute(0x940e, a, labels),
        "CBI" => word(0x9800 | (constant(a, 0, 31)? << 3) | constant(b, 0, 7)?),
        // The original's spelling of `cbr`.
        "CRB" => {
            let k = constant(b, 0, 255)?;
            present(a, "toString")?;
            let k = !k & 0xff;
            word(0x7000 | (dest(a, 16, 31)? & 0xf0) | ((k & 0xf0) << 4) | (k & 0xf))
        }
        "CLC" => word(0x9488),
        "CLH" => word(0x94d8),
        "CLI" => word(0x94f8),
        "CLN" => word(0x94a8),
        "CLR" => word(0x2400 | rd(a)? | rr(a)?),
        "CLS" => word(0x94c8),
        "CLT" => word(0x94e8),
        "CLV" => word(0x94b8),
        "CLZ" => word(0x9498),
        "COM" => word(0x9400 | rd(a)?),
        "CP" => word(0x1400 | rd(a)? | rr(b)?),
        "CPC" => word(0x0400 | rd(a)? | rr(b)?),
        "CPI" => word(0x3000 | (dest(a, 16, 31)? & 0xf0) | immediate(b)?),
        "CPSE" => word(0x1000 | rd(a)? | rr(b)?),
        "DEC" => word(0x940a | rd(a)?),
        "DES" => word(0x940b | (constant(a, 0, 15)? << 4)),
        "EICALL" => word(0x9519),
        "EIJMP" => word(0x9419),
        "ELPM" => load_program(0x95d8, 6, a, b),
        "EOR" => word(0x2400 | rd(a)? | rr(b)?),
        "FMUL" => word(0x0308 | (dest(a, 16, 23)? & 0x70) | (source(b, 16, 23)? & 0x7)),
        "FMULS" => word(0x0380 | (dest(a, 16, 23)? & 0x70) | (source(b, 16, 23)? & 0x7)),
        "FMULSU" => word(0x0388 | (dest(a, 16, 23)? & 0x70) | (source(b, 16, 23)? & 0x7)),
        "ICALL" => word(0x9509),
        "IJMP" => word(0x9409),
        "IN" => {
            let r = 0xb000 | rd(a)?;
            let port = constant(b, 0, 63)?;
            word(r | ((port & 0x30) << 5) | (port & 0x0f))
        }
        "INC" => word(0x9403 | rd(a)?),
        "JMP" => absolute(0x940c, a, labels),
        "LAC" => {
            z_first(a)?;
            word(0x9206 | rd(b)?)
        }
        "LAS" => {
            z_first(a)?;
            word(0x9205 | rd(b)?)
        }
        "LAT" => {
            z_first(a)?;
            word(0x9207 | rd(b)?)
        }
        "LD" => word(rd(a)? | pointer(b)?),
        "LDD" => word(rd(a)? | displaced(b)?),
        "LDI" => word(0xe000 | (dest(a, 16, 31)? & 0xf0) | immediate(b)?),
        "LDS" => {
            let k = constant(b, 0, 65535)?;
            Ok(Code::Words(vec![(0x9000 | rd(a)?) as u16, k as u16]))
        }
        "LPM" => load_program(0x95c8, 4, a, b),
        "LSL" => word(0x0c00 | rd(a)? | rr(a)?),
        "LSR" => word(0x9406 | rd(a)?),
        "MOV" => word(0x2c00 | rd(a)? | rr(b)?),
        // Odd registers are accepted and rounded down.
        "MOVW" => word(0x0100 | ((rd(a)? >> 1) & 0xf0) | ((rd(b)? >> 5) & 0xf)),
        "MUL" => word(0x9c00 | rd(a)? | rr(b)?),
        "MULS" => word(0x0200 | (dest(a, 16, 31)? & 0xf0) | (source(b, 16, 31)? & 0xf)),
        "MULSU" => word(0x0300 | (dest(a, 16, 23)? & 0x70) | (source(b, 16, 23)? & 0x7)),
        "NEG" => word(0x9401 | rd(a)?),
        "NOP" => word(0x0000),
        "OR" => word(0x2800 | rd(a)? | rr(b)?),
        "ORI" | "SBR" => word(0x6000 | (dest(a, 16, 31)? & 0xf0) | immediate(b)?),
        "OUT" => {
            let r = 0xb800 | rd(b)?;
            let port = constant(a, 0, 63)?;
            word(r | ((port & 0x30) << 5) | (port & 0x0f))
        }
        "POP" => word(0x900f | rd(a)?),
        "PUSH" => word(0x920f | rd(a)?),
        "RCALL" => relative(0xd000, a, at, labels),
        "RET" => word(0x9508),
        "RETI" => word(0x9518),
        "RJMP" => relative(0xc000, a, at, labels),
        "ROL" => word(0x1c00 | rd(a)? | rr(a)?),
        "ROR" => word(0x9407 | rd(a)?),
        "SBC" => word(0x0800 | rd(a)? | rr(b)?),
        "SBCI" => word(0x4000 | (dest(a, 16, 31)? & 0xf0) | immediate(b)?),
        "SBI" => word(0x9a00 | (constant(a, 0, 31)? << 3) | constant(b, 0, 7)?),
        "SBIC" => word(0x9900 | (constant(a, 0, 31)? << 3) | constant(b, 0, 7)?),
        "SBIS" => word(0x9b00 | (constant(a, 0, 31)? << 3) | constant(b, 0, 7)?),
        "SBRC" => word(0xfc00 | rd(a)? | constant(b, 0, 7)?),
        "SBRS" => word(0xfe00 | rd(a)? | constant(b, 0, 7)?),
        "SEC" => word(0x9408),
        "SEH" => word(0x9458),
        "SEI" => word(0x9478),
        "SEN" => word(0x9428),
        "SER" => word(0xef0f | (dest(a, 16, 31)? & 0xf0)),
        "SES" => word(0x9448),
        "SET" => word(0x9468),
        "SEV" => word(0x9438),
        "SEZ" => word(0x9418),
        "SLEEP" => word(0x9588),
        "SPM" => match a {
            None | Some("") => word(0x95e8),
            Some("Z+") => word(0x95f8),
            Some(_) => Err("Bad param to SPM".into()),
        },
        "ST" => {
            let r = 0x0200 | rd(b)?;
            word(r | pointer(a)?)
        }
        "STD" => {
            let r = 0x0200 | rd(b)?;
            word(r | displaced(a)?)
        }
        "STS" => {
            let k = constant(a, 0, 65535)?;
            Ok(Code::Words(vec![(0x9200 | rd(b)?) as u16, k as u16]))
        }
        "SUB" => word(0x1800 | rd(a)? | rr(b)?),
        "SUBI" => word(0x5000 | (dest(a, 16, 31)? & 0xf0) | immediate(b)?),
        "SWAP" => word(0x9402 | rd(a)?),
        "TST" => word(0x2000 | rd(a)? | rr(a)?),
        "WDR" => word(0x95a8),
        "XCH" => {
            let r = 0x9204 | rd(b)?;
            if a != Some("Z") {
                return Err("Bad param, not Z".into());
            }
            word(r)
        }
        _ => Err(format!("No such instruction: {mnemonic}")),
    }
}
