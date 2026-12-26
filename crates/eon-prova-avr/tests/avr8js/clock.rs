// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/clock.spec.ts`.
//! `clock.frequency` and the `time...` properties are here the frequency of the oscillator divided by the
//! prescaler, and the cycles of the oscillator by its frequency.

use eon_prova_avr::{Avr, CLOCK};

const HZ: u64 = 16_000_000;

// Clock Registers
const CLKPC: u16 = 0x61;

// Register bit names
const CLKPCE: u8 = 128;

fn chip() -> Avr {
    let mut avr = Avr::new(&[0; 0x1000], 8192);
    avr.add_clock(CLOCK, 16_000_000);
    avr
}

fn frequency(avr: &Avr) -> u64 {
    u64::from(avr.clock.hz()) / u64::from(avr.clock.prescaler())
}

/// The time since the start in the unit of which `per_second` make a second.
fn time(avr: &Avr, per_second: u64) -> u64 {
    avr.clock.oscillator_cycles(&avr.cpu) * per_second / HZ
}

fn divide_by_two_to(avr: &mut Avr, exponent: u8) {
    avr.write_data(CLKPC, CLKPCE);
    avr.write_data(CLKPC, exponent);
}

/// should set the prescaler when double-writing CLKPC
#[test]
fn should_set_the_prescaler_when_double_writing_clkpc() {
    let mut avr = chip();
    divide_by_two_to(&mut avr, 3); // Divide by 8 (2^3)
    assert_eq!(frequency(&avr), 2_000_000); // 2MHz
    assert_eq!(avr.read_data(CLKPC), 3);
}

/// should not update the prescaler if CLKPCE was not set CLKPC
#[test]
fn should_not_update_the_prescaler_if_clkpce_was_not_set_clkpc() {
    let mut avr = chip();
    avr.write_data(CLKPC, 3); // Divide by 8 (2^3)
    assert_eq!(frequency(&avr), HZ); // still 16MHz
    assert_eq!(avr.read_data(CLKPC), 0);
}

/// should not update the prescaler if more than 4 cycles passed since setting CLKPCE
#[test]
fn should_not_update_the_prescaler_if_more_than_4_cycles_passed_since_setting_clkpce() {
    let mut avr = chip();
    avr.write_data(CLKPC, CLKPCE);
    avr.cpu.cycles += 6;
    avr.write_data(CLKPC, 3); // Divide by 8 (2^3)
    assert_eq!(frequency(&avr), HZ); // still 16MHz
    assert_eq!(avr.read_data(CLKPC), 0);
}

/// should return the current prescaler value
#[test]
fn should_return_the_current_prescaler_value() {
    let mut avr = chip();
    divide_by_two_to(&mut avr, 5); // Divide by 32 (2^5)
    avr.cpu.cycles = 16_000_000;
    assert_eq!(avr.clock.prescaler(), 32);
}

/// should return current number of microseconds, derived from base freq + prescaler
#[test]
fn should_return_current_number_of_microseconds_derived_from_base_freq_prescaler() {
    let mut avr = chip();
    divide_by_two_to(&mut avr, 2); // Divide by 4 (2^2)
    avr.cpu.cycles = 16_000_000;
    assert_eq!(time(&avr, 1_000), 4_000); // 4 seconds
}

/// should return current number of milliseconds, derived from base freq + prescaler
#[test]
fn should_return_current_number_of_milliseconds_derived_from_base_freq_prescaler() {
    let mut avr = chip();
    divide_by_two_to(&mut avr, 2); // Divide by 4 (2^2)
    avr.cpu.cycles = 16_000_000;
    assert_eq!(time(&avr, 1_000_000), 4_000_000); // 4 seconds
}

/// should return current number of nanoseconds, derived from base freq + prescaler
#[test]
fn should_return_current_number_of_nanoseconds_derived_from_base_freq_prescaler() {
    let mut avr = chip();
    divide_by_two_to(&mut avr, 2); // Divide by 4 (2^2)
    avr.cpu.cycles = 16_000_000;
    assert_eq!(time(&avr, 1_000_000_000), 4_000_000_000); // 4 seconds
}

/// should correctly calculate time when changing the prescale value at runtime
#[test]
fn should_correctly_calculate_time_when_changing_the_prescale_value_at_runtime() {
    let mut avr = chip();
    avr.cpu.cycles = 16_000_000; // run 1 second at 16MHz
    divide_by_two_to(&mut avr, 2); // Divide by 4 (2^2)
    avr.cpu.cycles += 2 * 4_000_000; // run 2 more seconds at 4MhZ
    assert_eq!(time(&avr, 1_000), 3_000); // 3 seconds in total

    divide_by_two_to(&mut avr, 1); // Divide by 2 (2^1)
    avr.cpu.cycles += 8_000_000 / 2; // run 0.5 more seconds at 8MhZ
    assert_eq!(time(&avr, 1_000), 3_500); // 3.5 seconds in total
}
