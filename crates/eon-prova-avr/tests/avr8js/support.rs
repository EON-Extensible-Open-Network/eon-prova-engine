// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! What the ported tests share: avr8js' `utils/test-utils.ts`, and reading outputs where the original
//! has a mock function.

use eon_prova_avr::{Avr, Output, Signal};
use eon_prova_avrasm::{assemble, Assembled};

pub const SP: usize = 93;
pub const SREG: usize = 95;

const BREAK: u16 = 0x9598;

pub fn program(source: &str) -> Assembled {
    assemble(source).unwrap_or_else(|errors| panic!("assembly failed: {errors:?}"))
}

/// A chip without peripherals and with no program: `new CPU(new Uint16Array(1024))`.
pub fn bare() -> Avr {
    Avr::new(&[0; 1024], 8192)
}

pub fn word(avr: &Avr, address: usize) -> u16 {
    u16::from_le_bytes([avr.cpu.data[address], avr.cpu.data[address + 1]])
}

pub fn set_word(avr: &mut Avr, address: usize, value: u16) {
    avr.cpu.data[address..address + 2].copy_from_slice(&value.to_le_bytes());
}

/// A register without the effects of reading it: `cpu.data[address]`.
pub fn data(avr: &Avr, address: u16) -> u8 {
    avr.cpu.data[usize::from(address)]
}

/// `TestProgramRunner.runToAddress`; a byte address.
pub fn run_to_address(avr: &mut Avr, address: i64) {
    for _ in 0..5000 {
        if i64::from(avr.cpu.pc) * 2 == address {
            return;
        }
        run_instructions(avr, 1);
    }
    panic!("the program ran for too long");
}

/// `TestProgramRunner.runInstructions`.
pub fn run_instructions(avr: &mut Avr, count: usize) {
    for _ in 0..count {
        assert_ne!(
            avr.cpu.flash()[avr.cpu.pc as usize],
            BREAK,
            "BREAK instruction encountered"
        );
        avr.instruction();
        avr.tick();
    }
}

/// Everything the chip has said since the last call. `expect(listener).toHaveBeenCalledWith(...)` becomes
/// a look at this.
pub fn outputs(avr: &mut Avr) -> Vec<Output> {
    let mut outputs = Vec::new();
    avr.cpu.take_outputs(&mut outputs);
    outputs
}

/// The calls a listener of port `index` would have got: `(value, old)`.
pub fn port_calls(avr: &mut Avr, index: u8) -> Vec<(u8, u8)> {
    let call = |output: Output| match output.signal {
        Signal::Port {
            port, value, old, ..
        } if port == index => Some((value, old)),
        _ => None,
    };
    outputs(avr).into_iter().filter_map(call).collect()
}

/// `TestProgramRunner.runToBreak`, with a look at the chip after each instruction.
pub fn run_to_break(avr: &mut Avr, mut after_each: impl FnMut(&mut Avr)) {
    for _ in 0..5000 {
        if avr.cpu.flash()[avr.cpu.pc as usize] == BREAK {
            return;
        }
        run_instructions(avr, 1);
        after_each(avr);
    }
    panic!("the program ran for too long");
}
