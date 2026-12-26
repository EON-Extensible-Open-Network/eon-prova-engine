// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/watchdog.spec.ts`.

use eon_prova_avr::{Avr, Watchdog, CLOCK, WATCHDOG};

use crate::support::{data, program, run_instructions};

const R20: u16 = 20;

const MCUSR: u16 = 0x54;
const WDRF: u8 = 1 << 3;

const WDTCSR: u16 = 0x60;
const WDP0: u8 = 1 << 0;
const WDP1: u8 = 1 << 1;
const WDP2: u8 = 1 << 2;
const WDE: u8 = 1 << 3;
const WDCE: u8 = 1 << 4;
const WDP3: u8 = 1 << 5;
const WDIE: u8 = 1 << 6;

const INT_WDT: u32 = 0xc;

fn with(flash: &[u16]) -> Avr {
    let mut avr = Avr::new(flash, 8192);
    avr.add_clock(CLOCK, 16_000_000);
    avr.add_watchdog(WATCHDOG);
    avr
}

fn watchdog(avr: &Avr) -> &Watchdog {
    let Some(watchdog) = &avr.watchdog else {
        panic!("no watchdog");
    };
    watchdog
}

fn prescaler(avr: &Avr) -> u32 {
    watchdog(avr).prescaler(&avr.cpu)
}

/// A program that sets the watchdog to `mode` and then does `rest`. After its first four instructions
/// the watchdog is on.
fn enabled(mode: u8, rest: &str) -> Avr {
    let source = format!(
        "
    ; register addresses
    _REPLACE WDTCSR, {WDTCSR}

    ; Setup watchdog
    ldi r16, {}
    sts WDTCSR, r16
    ldi r16, {mode}
    sts WDTCSR, r16
{rest}
    break
  ",
        WDE | WDCE
    );
    let mut avr = with(&program(&source).words);

    // Setup: enable watchdog timer
    run_instructions(&mut avr, 4);
    assert!(watchdog(&avr).enabled());
    avr
}

/// should correctly calculate the prescaler from WDTCSR
#[test]
fn should_correctly_calculate_the_prescaler_from_wdtcsr() {
    let mut avr = with(&[0; 1024]);
    avr.write_data(WDTCSR, WDCE | WDE);
    avr.write_data(WDTCSR, 0);
    assert_eq!(prescaler(&avr), 2048);
    avr.write_data(WDTCSR, WDP2 | WDP1 | WDP0);
    assert_eq!(prescaler(&avr), 256 * 1024);
    avr.write_data(WDTCSR, WDP3 | WDP0);
    assert_eq!(prescaler(&avr), 1024 * 1024);
}

/// should not change the prescaler unless WDCE is set
#[test]
fn should_not_change_the_prescaler_unless_wdce_is_set() {
    let mut avr = with(&[0; 1024]);
    avr.write_data(WDTCSR, 0);
    assert_eq!(prescaler(&avr), 2048);
    avr.write_data(WDTCSR, WDP2 | WDP1 | WDP0);
    assert_eq!(prescaler(&avr), 2048);

    avr.write_data(WDTCSR, WDCE | WDE);
    avr.cpu.cycles += 5; // WDCE should expire after 4 cycles
    avr.write_data(WDTCSR, WDP2 | WDP1 | WDP0);
    assert_eq!(prescaler(&avr), 2048);
}

/// should reset the CPU when the timer expires
#[test]
fn should_reset_the_cpu_when_the_timer_expires() {
    let mut avr = enabled(WDE, "    nop");

    // Now we skip 8ms. Watchdog shouldn't fire, yet
    avr.cpu.cycles += 16000 * 8;
    run_instructions(&mut avr, 1);

    // Now we skip an extra 8ms. Watchdog should fire and reset!
    avr.cpu.cycles += 16000 * 8;
    avr.tick();
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.read_data(MCUSR), WDRF);
}

/// should extend the watchdog timeout when executing a WDR instruction
#[test]
fn should_extend_the_watchdog_timeout_when_executing_a_wdr_instruction() {
    let mut avr = enabled(WDE, "    wdr\n    nop");

    // Now we skip 8ms. Watchdog shouldn't fire, yet
    avr.cpu.cycles += 16000 * 8;
    run_instructions(&mut avr, 1);
    assert_ne!(avr.cpu.pc, 0);

    // Now we skip an extra 8ms. We extended the timeout with WDR, so watchdog won't fire yet
    avr.cpu.cycles += 16000 * 8;
    run_instructions(&mut avr, 1);
    assert_ne!(avr.cpu.pc, 0);

    // Finally, another 8ms bring us to 16ms since last WDR, and watchdog should fire
    avr.cpu.cycles += 16000 * 8;
    avr.tick();
    assert_eq!(avr.cpu.pc, 0);
}

/// should fire an interrupt when the watchdog expires and WDIE is set
#[test]
fn should_fire_an_interrupt_when_the_watchdog_expires_and_wdie_is_set() {
    let mut avr = enabled(WDE | WDIE, "    nop\n    sei");

    // Now we skip 8ms. Watchdog shouldn't fire, yet
    avr.cpu.cycles += 16000 * 8;
    run_instructions(&mut avr, 1);

    // Now we skip an extra 8ms. Watchdog should fire and jump to the interrupt handler
    avr.cpu.cycles += 16000 * 8;
    run_instructions(&mut avr, 1);

    assert_eq!(avr.cpu.pc, INT_WDT);
    // The watchdog timer should also clean the WDIE bit, so next timeout will reset the MCU.
    assert_eq!(avr.read_data(WDTCSR) & WDIE, 0);
}

/// should not reset the CPU if the watchdog has been disabled
#[test]
fn should_not_reset_the_cpu_if_the_watchdog_has_been_disabled() {
    let disable = format!(
        "
    ; disable watchdog
    ldi r16, {}
    sts WDTCSR, r16
    ldi r16, 0
    sts WDTCSR, r16

    ldi r20, 55
",
        WDE | WDCE
    );
    let mut avr = enabled(WDE, &disable);

    // Now we skip 8ms. Watchdog shouldn't fire, yet. We disable it.
    avr.cpu.cycles += 16000 * 8;
    run_instructions(&mut avr, 4);

    // Now we skip an extra 20ms. Watchdog shouldn't reset!
    avr.cpu.cycles += 16000 * 20;
    run_instructions(&mut avr, 1);
    assert_ne!(avr.cpu.pc, 0);
    assert_eq!(data(&avr, R20), 55); // assert that `ldi r20, 55` ran
}
