// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Random firmware: words, valid instructions, and programs that set up the peripherals first.

use crate::rng::Random;

const SEI: u16 = 0x9478;
const RETI: u16 = 0x9518;

/// LDI r`d`, `k` with `d` from 16 to 31.
fn ldi(d: u16, k: u8) -> u16 {
    let k = u16::from(k);
    0xe000 | (k & 0xf0) << 4 | (d - 16) << 4 | k & 0xf
}

/// STS `address`, r`d`.
fn sts(out: &mut Vec<u16>, address: u16, d: u16) {
    out.extend([0x9200 | d << 4, address]);
}

/// RJMP at word `at` to word `to`.
fn jump(at: usize, to: usize) -> u16 {
    0xc000 | (to.wrapping_sub(at + 1) & 0xfff) as u16
}

fn rjmp(distance: i32) -> u16 {
    0xc000 | (distance & 0xfff) as u16
}

/// An address that is interesting to read or write.
fn address(random: &mut Random, registers: &[u16]) -> u16 {
    match random.below(8) {
        0..4 => random.pick(registers),
        4 => random.below(0x100) as u16,
        5 => 0x100 + random.below(0x900) as u16,
        6 => random.pick(&[0, 1, 0xff, 0x100, 0x8ff, 0x900, 0x7fff, 0xfffe, 0xffff]),
        _ => random.word(),
    }
}

/// One valid instruction, sometimes two or three words.
fn instruction(random: &mut Random, registers: &[u16], out: &mut Vec<u16>) {
    let d = random.below(32) as u16;
    let r = random.below(32) as u16;
    let k = random.byte();
    let two_registers = (r & 0x10) << 5 | d << 4 | r & 0xf;
    let io = |random: &mut Random| {
        let low: Vec<u16> = registers.iter().copied().filter(|&a| a < 0x60).collect();
        if random.one_in(5) {
            random.below(64) as u16
        } else {
            random.pick(&low) - 0x20
        }
    };
    match random.below(24) {
        // Loads and stores through a pointer, direct, and with a displacement.
        0 | 1 => {
            let mode = random.pick(&[1, 2, 4, 5, 6, 7, 9, 10, 12, 13, 14, 15]);
            out.push(0x9000 | d << 4 | mode);
        }
        2 | 3 => {
            let mode = random.pick(&[1, 2, 4, 5, 6, 7, 9, 10, 12, 13, 14, 15]);
            out.push(0x9200 | d << 4 | mode);
        }
        4 => {
            let load = random.one_in(2);
            let target = address(random, registers);
            out.extend([0x9000 | u16::from(!load) << 9 | d << 4, target]);
        }
        5 => {
            let q = random.below(64) as u16;
            let displacement = (q & 0x20) << 8 | (q & 0x18) << 7 | q & 7;
            out.push(0x8000 | (random.word() & 0x0208) | displacement | d << 4);
        }
        // The stack.
        6 => out.push(random.pick(&[0x920f, 0x900f]) | d << 4),
        // A pointer, or the stack pointer, to somewhere.
        7 => {
            let target = address(random, registers);
            let [low, high] = target.to_le_bytes();
            if random.one_in(4) {
                out.extend([ldi(16, low), 0xbf0d, ldi(16, high), 0xbf0e]);
            } else {
                let pointer = 26 + 2 * random.below(3) as u16;
                out.extend([ldi(pointer, low), ldi(pointer + 1, high)]);
            }
        }
        // Jumps, calls and returns.
        8 => {
            let near = random.below(33) as i32 - 16;
            match random.below(8) {
                0 => out.push(rjmp(near)),
                1 => out.push(0xd000 | (near & 0xfff) as u16),
                2 => out.push(random.pick(&[0x9508, RETI])),
                3 => out.push(random.pick(&[0x9409, 0x9509, 0x9419, 0x9519])),
                4 => out.extend([random.pick(&[0x940c, 0x940e]), random.below(512) as u16]),
                5 => out.push(0x940c | random.word() & 0x01f3),
                6 => out.push(rjmp(random.below(0x1000) as i32)),
                _ => out.push(0xd000 | random.word() & 0xfff),
            }
        }
        9 => {
            let near = (random.below(33) as i32 - 16) as u16;
            out.push(0xf000 | (random.word() & 0x0400) | (near & 0x7f) << 3 | u16::from(k & 7));
        }
        // Skips: CPSE, SBRC, SBRS, SBIC, SBIS.
        10 => match random.below(3) {
            0 => out.push(0x1000 | two_registers),
            1 => out.push(0xfc00 | (random.word() & 0x0200) | d << 4 | u16::from(k & 7)),
            _ => out.push(random.pick(&[0x9900, 0x9b00]) | u16::from(k)),
        },
        // CBI and SBI.
        11 => out.push(random.pick(&[0x9800, 0x9a00]) | u16::from(k)),
        // IN and OUT.
        12 | 13 => {
            let a = io(random);
            let op = random.pick(&[0xb000, 0xb800, 0xb800]);
            out.push(op | (a & 0x30) << 5 | d << 4 | a & 0xf);
        }
        // SREG.
        14 => match random.below(3) {
            0 => out.push(SEI),
            1 => out.push(0x9408 | (u16::from(k) & 0xf0)),
            _ => out.extend([ldi(16 + d % 16, k), 0xbf0f | (16 + d % 16) << 4]),
        },
        15 | 16 => out.push(ldi(16 + d % 16, random.value())),
        17..22 => other(random, d, r, k, out),
        // A register of a peripheral.
        _ => {
            let target = random.pick(registers);
            out.push(ldi(16, random.value()));
            sts(out, target, 16);
        }
    }
}

/// Instructions on registers only, and the few that stand alone.
fn other(random: &mut Random, d: u16, r: u16, k: u8, out: &mut Vec<u16>) {
    let two_registers = (r & 0x10) << 5 | d << 4 | r & 0xf;
    match random.below(5) {
        // Arithmetic with two registers, and with a constant.
        0 => {
            let op = random.pick(&[
                0x0400, 0x0800, 0x0c00, 0x1400, 0x1800, 0x1c00, 0x2000, 0x2400, 0x2800, 0x2c00,
                0x9c00,
            ]);
            out.push(op | two_registers);
        }
        1 => {
            let op = random.pick(&[0x3000, 0x4000, 0x5000, 0x6000, 0x7000]);
            out.push(op | (u16::from(k) & 0xf0) << 4 | (d % 16) << 4 | u16::from(k & 0xf));
        }
        // With one register.
        2 => {
            let op = random.pick(&[0, 1, 2, 3, 5, 6, 7, 10]);
            out.push(0x9400 | d << 4 | op);
        }
        // Words, multiplications, bits.
        3 => match random.below(4) {
            0 => out.push(0x9600 | u16::from(k) | random.word() & 0x0100),
            1 => out.push(0x0100 | u16::from(k)),
            2 => out.push(0x0200 | u16::from(k) | random.word() & 0x0100),
            _ => out.push(0xf800 | (random.word() & 0x0200) | d << 4 | u16::from(k & 7)),
        },
        // LPM, ELPM, SLEEP, WDR, SPM, NOP.
        _ => out.push(random.pick(&[0x95c8, 0x95d8, 0x9588, 0x95a8, 0x95e8, 0x0000, 0x95a8])),
    }
}

fn body(random: &mut Random, registers: &[u16], out: &mut Vec<u16>, words: usize) {
    while out.len() < words {
        instruction(random, registers, out);
    }
}

pub fn words(random: &mut Random, length: usize) -> Vec<u16> {
    (0..length).map(|_| random.word()).collect()
}

pub fn valid(random: &mut Random, registers: &[u16], length: usize) -> Vec<u16> {
    let mut out = Vec::new();
    body(random, registers, &mut out, length);
    out.truncate(length);
    out
}

/// A value for `register` that often starts something.
fn setting(random: &mut Random, register: u16) -> u8 {
    let value = random.value();
    match register {
        // TCCR0B, TCCR1B of the ATmega328P, TCCR0B of the ATtiny85: often an external clock.
        0x45 | 0x81 | 0x53 if random.one_in(3) => value & !7 | 6 | value & 1,
        0x45 | 0x81 | 0x53 | 0xb1 | 0x50 if random.one_in(2) => value & !7 | 1,
        // UCSR0B, TWCR, ADCSRA: often switched on.
        0xc1 if random.one_in(2) => value | 0x18,
        0xbc if random.one_in(2) => value | 0x84,
        0x7a | 0x26 if random.one_in(2) => value | 0xc0,
        _ => value,
    }
}

/// Writes random registers with interrupts off, switches them on, then runs random instructions; or
/// hammers a few registers in a tight loop.
pub fn set_up(random: &mut Random, registers: &[u16], length: usize) -> Vec<u16> {
    const VECTORS: usize = 0x40;
    let mut out = vec![0x940c, VECTORS as u16];
    // Vectors are one word apart on the ATtiny85 and two on the ATmega328P: any word can be one.
    while out.len() < VECTORS {
        out.push(match random.below(4) {
            0 | 1 => RETI,
            2 => jump(out.len(), VECTORS + random.below(64) as usize),
            _ => 0x940a | (random.below(32) as u16) << 4, // DEC
        });
    }
    // The stack at the end of 256 bytes or more of RAM.
    out.extend([ldi(16, random.byte() | 0x80), 0xbf0d, ldi(16, 1), 0xbf0e]);
    for _ in 0..random.below(48) {
        let register = random.pick(registers);
        if register == 0x5d || register == 0x5e {
            continue;
        }
        // Writes that are allowed only shortly after another.
        match register {
            0x61 | 0x46 => out.extend([ldi(17, 0x80)]),
            0x60 | 0x41 => out.extend([ldi(17, 0x18)]),
            0x3f | 0x3c => out.extend([ldi(17, 0x04)]),
            _ => {}
        }
        out.push(ldi(16, setting(random, register)));
        if matches!(register, 0x61 | 0x46 | 0x60 | 0x41 | 0x3f | 0x3c) {
            sts(&mut out, register, 17);
        }
        sts(&mut out, register, 16);
    }
    out.push(SEI);
    if random.one_in(4) {
        let start = out.len();
        out.extend([ldi(16, random.value()), ldi(17, random.value())]);
        for d in 16..16 + 1 + random.below(2) as u16 {
            let register = random.pick(registers);
            sts(&mut out, register, d);
        }
        out.push(jump(out.len(), start));
    } else {
        let start = out.len();
        let end = start + length;
        body(random, registers, &mut out, end);
        out.push(jump(out.len(), start));
    }
    out
}
