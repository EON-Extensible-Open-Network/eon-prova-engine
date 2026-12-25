// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `cpu/interrupt.spec.ts`.

use eon_prova_avr::Avr;

use crate::support::{SP, SREG};

/// should execute interrupt handler
#[test]
fn should_execute_interrupt_handler() {
    let mut avr = Avr::new(&vec![0; 0x8000], 8192);
    avr.cpu.pc = 0x520;
    avr.cpu.data[SP + 1] = 0;
    avr.cpu.data[SP] = 0x80; // SP <- 0x80
    avr.cpu.data[SREG] = 0b1000_0001; // SREG <- I------C
    avr.cpu.interrupt(5);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.pc, 5);
    assert_eq!(avr.cpu.data[SP], 0x7e);
    assert_eq!(avr.cpu.data[0x80], 0x20); // Return addr low
    assert_eq!(avr.cpu.data[0x7f], 0x5); // Return addr high
    assert_eq!(avr.cpu.data[SREG], 0b0000_0001); // SREG: -------C
}

/// should push a 3-byte return address when running in 22-bit PC mode (issue #58)
#[test]
fn should_push_a_3_byte_return_address_when_running_in_22_bit_pc_mode() {
    let mut avr = Avr::new(&vec![0; 0x8_0000], 8192);
    assert!(avr.cpu.pc_22_bits());

    avr.cpu.pc = 0x10520;
    avr.cpu.data[SP + 1] = 0;
    avr.cpu.data[SP] = 0x80; // SP <- 0x80
    avr.cpu.data[SREG] = 0b1000_0001; // SREG <- I------C

    avr.cpu.interrupt(5);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.pc, 5);
    assert_eq!(avr.cpu.data[SP], 0x7d); // SP should decrement by 3
    assert_eq!(avr.cpu.data[0x80], 0x20); // Return addr low
    assert_eq!(avr.cpu.data[0x7f], 0x05); // Return addr high
    assert_eq!(avr.cpu.data[0x7e], 0x1); // Return addr extended
    assert_eq!(avr.cpu.data[SREG], 0b0000_0001); // SREG: -------C
}
