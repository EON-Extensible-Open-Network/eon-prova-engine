// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/eeprom.spec.ts`.
//! The original's `EEPROMMemoryBackend` is the `memory` of the peripheral.

use eon_prova_avr::{Avr, Eeprom, EEPROM};

use crate::support::{data, program, run_instructions, SREG};

// EEPROM Registers
const EECR: u16 = 0x3f;
const EEDR: u16 = 0x40;
const EEARL: u16 = 0x41;
const EEARH: u16 = 0x42;

// Register bit names
const EERE: u8 = 1;
const EEPE: u8 = 2;
const EEMPE: u8 = 4;
const EERIE: u8 = 8;

fn with(flash: &[u16]) -> Avr {
    let mut avr = Avr::new(flash, 8192);
    avr.add_eeprom(EEPROM, 1024);
    avr
}

fn chip() -> Avr {
    with(&[0; 0x1000])
}

fn eeprom(avr: &mut Avr) -> &mut Eeprom {
    let Some(eeprom) = &mut avr.eeprom else {
        panic!("no EEPROM");
    };
    eeprom
}

/// Sets address and data, then EEMPE.
fn arm(avr: &mut Avr, address: u8, value: u8) {
    avr.write_data(EEDR, value);
    avr.write_data(EEARL, address);
    avr.write_data(EEARH, 0);
    avr.write_data(EECR, EEMPE);
}

/// should return 0xff when reading from an empty location
#[test]
fn should_return_0xff_when_reading_from_an_empty_location() {
    let mut avr = chip();
    avr.write_data(EEARL, 0);
    avr.write_data(EEARH, 0);
    avr.write_data(EECR, EERE);
    avr.tick();
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(data(&avr, EEDR), 0xff);
}

/// should return the value stored at the given EEPROM address
#[test]
fn should_return_the_value_stored_at_the_given_eeprom_address() {
    let mut avr = chip();
    eeprom(&mut avr).memory[0x250] = 0x42;
    avr.write_data(EEARL, 0x50);
    avr.write_data(EEARH, 0x2);
    avr.write_data(EECR, EERE);
    avr.tick();
    assert_eq!(data(&avr, EEDR), 0x42);
}

/// should write a byte to the given EEPROM address
#[test]
fn should_write_a_byte_to_the_given_eeprom_address() {
    let mut avr = chip();
    arm(&mut avr, 15, 0x55);
    avr.write_data(EECR, EEPE);
    avr.tick();
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(eeprom(&mut avr).memory[15], 0x55);
    assert_eq!(data(&avr, EECR) & EEPE, EEPE);
}

/// should not erase the memory when writing if EEPM1 is high
#[test]
fn should_not_erase_the_memory_when_writing_if_eepm1_is_high() {
    // We subtract 0x20 to translate from RAM address space to I/O register space
    let source = format!(
        "
        _REPLACE EEARL, {}
        _REPLACE EEDR, {}
        _REPLACE EECR, {}

        LDI r16, 0x55
        OUT EEDR, r16
        LDI r16, 9
        OUT EEARL, r16
        SBI EECR, 5     ; EECR |= EEPM1
        SBI EECR, 2     ; EECR |= EEMPE
        SBI EECR, 1     ; EECR |= EEPE
      ",
        EEARL - 0x20,
        EEDR - 0x20,
        EECR - 0x20
    );
    let program = program(&source);
    let mut avr = with(&program.words);
    eeprom(&mut avr).memory[9] = 0x0f;

    run_instructions(&mut avr, program.lines.len());

    // EEPROM was 0x0f, and our program wrote 0x55.
    // Since write (without erase) only clears bits, we expect 0x05 now.
    assert_eq!(eeprom(&mut avr).memory[9], 0x05);
}

/// should clear the EEPE bit and fire an interrupt when write has been completed
#[test]
fn should_clear_the_eepe_bit_and_fire_an_interrupt_when_write_has_been_completed() {
    let mut avr = chip();
    arm(&mut avr, 15, 0x55);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.write_data(EECR, EEPE | EERIE);
    avr.cpu.cycles += 1000;
    avr.tick();
    // At this point, write shouldn't be complete yet
    assert_eq!(data(&avr, EECR) & EEPE, EEPE);
    assert_eq!(avr.cpu.pc, 0);
    avr.cpu.cycles += 10_000_000;
    // And now, 10 million cycles later, it should.
    avr.tick();
    assert_eq!(eeprom(&mut avr).memory[15], 0x55);
    assert_eq!(data(&avr, EECR) & EEPE, 0);
    assert_eq!(avr.cpu.pc, 0x2c); // EEPROM Ready interrupt
}

/// should clear the fire an interrupt when there is a pending interrupt and the interrupt flag is enabled (issue #110)
#[test]
fn should_clear_the_fire_an_interrupt_when_there_is_a_pending_interrupt_and_the_interrupt_flag_is_enabled(
) {
    let mut avr = chip();
    arm(&mut avr, 15, 0x55);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.write_data(EECR, EEPE);
    avr.cpu.cycles += 1000;
    avr.tick();
    // At this point, write shouldn't be complete yet
    assert_eq!(data(&avr, EECR) & EEPE, EEPE);
    assert_eq!(avr.cpu.pc, 0);
    avr.cpu.cycles += 10_000_000;
    // And now, 10 million cycles later, it should.
    avr.tick();
    assert_eq!(eeprom(&mut avr).memory[15], 0x55);
    assert_eq!(data(&avr, EECR) & EEPE, 0);
    avr.write_data(EECR, EERIE);
    avr.tick();
    assert_eq!(avr.cpu.pc, 0x2c); // EEPROM Ready interrupt
}

/// should skip the write if EEMPE is clear
#[test]
fn should_skip_the_write_if_eempe_is_clear() {
    let mut avr = chip();
    arm(&mut avr, 15, 0x55);
    avr.cpu.cycles = 8; // waiting for more than 4 cycles should clear EEMPE
    avr.tick();
    avr.write_data(EECR, EEPE);
    avr.tick();
    // Ensure that nothing was written, and EEPE bit is clear
    assert_eq!(avr.cpu.cycles, 8);
    assert_eq!(eeprom(&mut avr).memory[15], 0xff);
    assert_eq!(data(&avr, EECR) & EEPE, 0);
}

/// should skip the write if another write is already in progress
#[test]
fn should_skip_the_write_if_another_write_is_already_in_progress() {
    let mut avr = chip();

    // Write 0x55 to address 15
    arm(&mut avr, 15, 0x55);
    avr.write_data(EECR, EEPE);
    avr.tick();
    assert_eq!(avr.cpu.cycles, 2);

    // Write 0x66 to address 16 (first write is still in progress)
    arm(&mut avr, 16, 0x66);
    avr.write_data(EECR, EEPE);
    avr.tick();

    // Ensure that second write didn't happen
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(eeprom(&mut avr).memory[15], 0x55);
    assert_eq!(eeprom(&mut avr).memory[16], 0xff);
}

/// should write two bytes sucessfully
#[test]
fn should_write_two_bytes_sucessfully() {
    let mut avr = chip();

    // Write 0x55 to address 15
    arm(&mut avr, 15, 0x55);
    avr.write_data(EECR, EEPE);
    avr.tick();
    assert_eq!(avr.cpu.cycles, 2);

    // wait long enough time for the first write to finish
    avr.cpu.cycles += 10_000_000;
    avr.tick();

    // Write 0x66 to address 16
    arm(&mut avr, 16, 0x66);
    avr.write_data(EECR, EEPE);
    avr.tick();

    // Ensure both writes took place
    assert_eq!(avr.cpu.cycles, 10_000_004);
    assert_eq!(eeprom(&mut avr).memory[15], 0x55);
    assert_eq!(eeprom(&mut avr).memory[16], 0x66);
}

/// should only erase the memory when EEPM0 is high
#[test]
fn should_only_erase_the_memory_when_eepm0_is_high() {
    // We subtract 0x20 to translate from RAM address space to I/O register space
    let source = format!(
        "
        _REPLACE EEARL, {}
        _REPLACE EEDR, {}
        _REPLACE EECR, {}

        LDI r16, 0x55
        OUT EEDR, r16
        LDI r16, 9
        OUT EEARL, r16
        SBI EECR, 4     ; EECR |= EEPM0
        SBI EECR, 2     ; EECR |= EEMPE
        SBI EECR, 1     ; EECR |= EEPE
      ",
        EEARL - 0x20,
        EEDR - 0x20,
        EECR - 0x20
    );
    let program = program(&source);
    let mut avr = with(&program.words);
    eeprom(&mut avr).memory[9] = 0x22;

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(eeprom(&mut avr).memory[9], 0xff);
}
