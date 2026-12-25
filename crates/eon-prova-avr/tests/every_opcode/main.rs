// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! All 65 536 opcodes, from pseudo-random states, with 16 and 22 bits of program counter, do what they do
//! in unmodified avr8js 0.21.1. `expected.txt` comes from `record.mjs`. For more states per opcode, record
//! another file and name it in `EON_PROVA_EVERY_OPCODE`.

use eon_prova_avr::Avr;

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 >> 8
    }

    /// Mostly an address near the RAM, sometimes any.
    fn pointer(&mut self) -> u16 {
        let r = self.next();
        (if r & 0x3_0000 != 0 { r & 0x1ff } else { r }) as u16
    }
}

/// One hash per flash size and high byte of the opcode.
fn hashes(states: usize) -> Vec<String> {
    let mut random = Random(1);
    let mut lines = Vec::new();
    for words in [0x2000, 0x2_0000] {
        let flash: Vec<u16> = (0..words)
            .map(|i: u32| (i.wrapping_mul(40503) >> 3) as u16)
            .collect();
        let mut avr = Avr::new(&flash, 0x60);
        for high in 0..=0xff {
            let mut hash = 0x811c_9dc5_u32;
            let mut mix = |byte: u8| hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
            for low in 0..=0xff {
                for _ in 0..states {
                    let cpu = &mut avr.cpu;
                    for register in &mut cpu.data[..26] {
                        *register = random.next() as u8;
                    }
                    for pointer in cpu.data[26..32].as_chunks_mut::<2>().0 {
                        *pointer = random.pointer().to_le_bytes();
                    }
                    cpu.data[0x5b] = random.next() as u8 & 7;
                    cpu.data[0x5c] = random.next() as u8 & 3;
                    cpu.set_sp(0x100 + (random.next() % 0x5c) as u16);
                    cpu.data[0x5f] = random.next() as u8;
                    cpu.pc = 0x900 + random.next() % (words - 0x1200);
                    cpu.cycles = 0;
                    let pc = cpu.pc as usize;
                    let opcode = u16::from_be_bytes([high, low]);
                    cpu.write_flash(pc, &[opcode, random.pointer()]);
                    avr.instruction();
                    let cpu = &mut avr.cpu;
                    cpu.write_flash(pc, &flash[pc..pc + 2]);
                    cpu.data[..0x160].iter().copied().for_each(&mut mix);
                    cpu.pc.to_le_bytes().into_iter().for_each(&mut mix);
                    let cycles = cpu.cycles as u32;
                    cycles.to_le_bytes().into_iter().for_each(&mut mix);
                }
            }
            lines.push(format!("{hash:08x}"));
        }
    }
    lines
}

#[test]
fn every_opcode_does_what_it_does_in_avr8js() {
    let file = std::env::var("EON_PROVA_EVERY_OPCODE").ok();
    let recorded = file.map(|path| std::fs::read_to_string(path).unwrap());
    let recorded = recorded.unwrap_or_else(|| include_str!("expected.txt").into());
    let (states, expected) = recorded.split_once('\n').unwrap();
    let expected: Vec<_> = expected.lines().collect();
    let mine = hashes(states.trim().parse().unwrap());
    assert_eq!(expected.len(), mine.len());
    let words = |i: usize| if i < 256 { 0x2000 } else { 0x2_0000 };
    let wrong: Vec<_> = (0..mine.len())
        .filter(|&i| mine[i] != expected[i])
        .map(|i| format!("{} words, opcodes {:02x}__", words(i), i % 256))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
