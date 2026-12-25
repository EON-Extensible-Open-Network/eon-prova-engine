// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/gpio.spec.ts`. One of its 22 tests has no counterpart: "should remove the given
//! listener", because nobody listens; the changes are a list that is read.

use eon_prova_avr::{Avr, PinOverride, PinState, PortConfig, PORT_B, PORT_D};

use crate::support::{bare, port_calls, program, run_instructions, SREG};

const PINB: u16 = 0x23;
const DDRB: u16 = 0x24;
const PORTB: u16 = 0x25;
const PIND: u16 = 0x29;
const DDRD: u16 = 0x2a;
const PORTD: u16 = 0x2b;
const PCIFR: u16 = 0x3b;
const EIFR: u16 = 0x3c;
const EIMSK: u16 = 0x3d;
const PCICR: u16 = 0x68;
const EICRA: u16 = 0x69;
const PCMSK0: u16 = 0x6b;

// Register bits
const INT0: u8 = 0;
const ISC00: u8 = 0;
const ISC01: u8 = 1;
const PCIE0: u8 = 0;
const PCINT3: u8 = 3;

// Interrupt vector addresses
const PC_INT_INT0: u32 = 2;
const PC_INT_PCINT0: u32 = 6;

fn with(config: PortConfig) -> (Avr, u8) {
    let mut avr = bare();
    let port = avr.add_port(config);
    (avr, port)
}

fn data(avr: &Avr, register: u16) -> u8 {
    avr.cpu.data[usize::from(register)]
}

/// should invoke the listeners when the port is written to
#[test]
fn should_invoke_the_listeners_when_the_port_is_written_to() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0x0f);
    port_calls(&mut avr, port);
    avr.write_data(PORTB, 0x55);
    assert_eq!(port_calls(&mut avr, port), [(0x55, 0)]);
    assert_eq!(data(&avr, PINB), 0x5); // PINB should return port value
}

/// should invoke the listeners when DDR changes (issue #28)
#[test]
fn should_invoke_the_listeners_when_ddr_changes() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(PORTB, 0x55);
    port_calls(&mut avr, port);
    avr.write_data(DDRB, 0xf0);
    assert_eq!(port_calls(&mut avr, port), [(0x55, 0x55)]);
}

/// should invoke the listeners when pullup register enabled (issue #62)
#[test]
fn should_invoke_the_listeners_when_pullup_register_enabled() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(PORTB, 0x55);
    assert_eq!(port_calls(&mut avr, port), [(0x55, 0)]);
}

/// should toggle the pin when writing to the PIN register
#[test]
fn should_toggle_the_pin_when_writing_to_the_pin_register() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0x0f);
    avr.write_data(PORTB, 0x55);
    avr.write_data(PINB, 0x01);
    assert_eq!(port_calls(&mut avr, port).last(), Some(&(0x54, 0x55)));
    assert_eq!(data(&avr, PINB), 0x4); // PINB should return port value
}

/// should only affect one pin when writing to PIN using SBI (issue #103)
#[test]
fn should_only_affect_one_pin_when_writing_to_pin_using_sbi() {
    let source = format!(
        "
        ; register addresses
        _REPLACE DDRD, {}
        _REPLACE PIND, {}
        _REPLACE PORTD, {}

        ; Setup
        ldi r24, 0x48
        out DDRD, r24
        out PORTD, r24

        ; Now toggle pin 6 with SBI
        sbi PIND, 6

        break
        ",
        DDRD - 0x20,
        PIND - 0x20,
        PORTD - 0x20
    );
    let mut avr = Avr::new(&program(&source).words, 8192);
    let port = avr.add_port(PORT_D);

    // Setup: pins 6, 3 are output, set to HIGH
    run_instructions(&mut avr, 3);
    assert_eq!(port_calls(&mut avr, port).last(), Some(&(0x48, 0x0)));
    assert_eq!(data(&avr, PORTD), 0x48);

    // Now we toggle pin 6
    run_instructions(&mut avr, 1);
    assert_eq!(port_calls(&mut avr, port), [(0x08, 0x48)]);
    assert_eq!(data(&avr, PORTD), 0x8);
}

/// should update the PIN register on output compare (OCR) match (issue #102)
#[test]
fn should_update_the_pin_register_on_output_compare_match() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 1 << 1);
    avr.override_pin(PORTB, 1, PinOverride::Set);
    assert_eq!(avr.pin_state(port, 1), Some(PinState::High));
    assert_eq!(data(&avr, PINB), 1 << 1);
    avr.override_pin(PORTB, 1, PinOverride::Clear);
    assert_eq!(avr.pin_state(port, 1), Some(PinState::Low));
    assert_eq!(data(&avr, PINB), 0);
}

/// should return PinState.High when the pin set to output and HIGH
#[test]
fn should_return_high_when_the_pin_set_to_output_and_high() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0x1);
    avr.write_data(PORTB, 0x1);
    assert_eq!(avr.pin_state(port, 0), Some(PinState::High));
}

/// should return PinState.Low when the pin set to output and LOW
#[test]
fn should_return_low_when_the_pin_set_to_output_and_low() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0x8);
    avr.write_data(PORTB, 0xf7);
    assert_eq!(avr.pin_state(port, 3), Some(PinState::Low));
}

/// should return PinState.Input by default (reset state)
#[test]
fn should_return_input_by_default() {
    let (avr, port) = with(PORT_B);
    assert_eq!(avr.pin_state(port, 1), Some(PinState::Input));
}

/// should return PinState.InputPullUp when the pin is set to input with pullup
#[test]
fn should_return_input_pull_up_when_the_pin_is_set_to_input_with_pullup() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0);
    avr.write_data(PORTB, 0x2);
    assert_eq!(avr.pin_state(port, 1), Some(PinState::InputPullUp));
}

/// should reflect the current port state when called inside a listener
#[test]
fn should_reflect_the_current_port_state_when_a_change_is_reported() {
    // Related issue: https://github.com/wokwi/avr8js/issues/9
    let (mut avr, port) = with(PORT_B);
    assert_eq!(avr.pin_state(port, 0), Some(PinState::Input));
    avr.write_data(DDRB, 0x01);
    port_calls(&mut avr, port);
    avr.write_data(PORTB, 0x01);
    assert_eq!(port_calls(&mut avr, port).len(), 1);
    assert_eq!(avr.pin_state(port, 0), Some(PinState::High));
}

/// should reflect the current port state when called inside a listener after DDR change
#[test]
fn should_reflect_the_current_port_state_when_a_change_is_reported_after_ddr_change() {
    // Related issue: https://github.com/wokwi/avr8js/issues/47
    let (mut avr, port) = with(PORT_B);
    assert_eq!(avr.pin_state(port, 0), Some(PinState::Input));
    avr.write_data(DDRB, 0x01);
    assert_eq!(port_calls(&mut avr, port).len(), 1);
    assert_eq!(avr.pin_state(port, 0), Some(PinState::Low));
}

/// should set the value of the given pin
#[test]
fn should_set_the_value_of_the_given_pin() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0);
    avr.set_pin(port, 4, true);
    assert_eq!(data(&avr, PINB), 0x10);
    avr.set_pin(port, 4, false);
    assert_eq!(data(&avr, PINB), 0x0);
}

/// should only update PIN register when pin in Input mode
#[test]
fn should_only_update_pin_register_when_pin_in_input_mode() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(DDRB, 0x10);
    avr.write_data(PORTB, 0x0);
    avr.set_pin(port, 4, true);
    assert_eq!(data(&avr, PINB), 0x0);
    avr.write_data(DDRB, 0x0);
    assert_eq!(data(&avr, PINB), 0x10);
}

/// should generate INT0 interrupt on rising edge
#[test]
fn should_generate_int0_interrupt_on_rising_edge() {
    let (mut avr, port) = with(PORT_D);
    avr.write_data(EIMSK, 1 << INT0);
    avr.write_data(EICRA, (1 << ISC01) | (1 << ISC00));

    assert_eq!(data(&avr, EIFR), 0);
    avr.set_pin(port, 2, true);
    assert_eq!(data(&avr, EIFR), 1 << INT0);

    avr.cpu.data[SREG] = 0x80; // SREG: I------- (enable interrupts)
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_INT0);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(data(&avr, EIFR), 0);

    avr.set_pin(port, 2, false);
    assert_eq!(data(&avr, EIFR), 0);
}

/// should generate INT0 interrupt on falling edge
#[test]
fn should_generate_int0_interrupt_on_falling_edge() {
    let (mut avr, port) = with(PORT_D);
    avr.write_data(EIMSK, 1 << INT0);
    avr.write_data(EICRA, 1 << ISC01);

    assert_eq!(data(&avr, EIFR), 0);
    avr.set_pin(port, 2, true);
    assert_eq!(data(&avr, EIFR), 0);
    avr.set_pin(port, 2, false);
    assert_eq!(data(&avr, EIFR), 1 << INT0);

    avr.cpu.data[SREG] = 0x80; // SREG: I------- (enable interrupts)
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_INT0);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(data(&avr, EIFR), 0);
}

/// should generate INT0 interrupt on level change
#[test]
fn should_generate_int0_interrupt_on_level_change() {
    let (mut avr, port) = with(PORT_D);
    avr.write_data(EIMSK, 1 << INT0);
    avr.write_data(EICRA, 1 << ISC00);

    assert_eq!(data(&avr, EIFR), 0);
    avr.set_pin(port, 2, true);
    assert_eq!(data(&avr, EIFR), 1 << INT0);
    avr.write_data(EIFR, 1 << INT0);
    assert_eq!(data(&avr, EIFR), 0);
    avr.set_pin(port, 2, false);
    assert_eq!(data(&avr, EIFR), 1 << INT0);
}

/// should a sticky INT0 interrupt while the pin level is low
#[test]
fn should_a_sticky_int0_interrupt_while_the_pin_level_is_low() {
    let (mut avr, port) = with(PORT_D);
    avr.write_data(EIMSK, 1 << INT0);
    avr.write_data(EICRA, 0);
    assert_eq!(data(&avr, EIFR), 0);

    avr.set_pin(port, 2, true);
    assert_eq!(data(&avr, EIFR), 0);

    avr.set_pin(port, 2, false);
    assert_eq!(data(&avr, EIFR), 1 << INT0);

    // This is a sticky interrupt, verify we can't clear the flag:
    avr.write_data(EIFR, 1 << INT0);
    assert_eq!(data(&avr, EIFR), 1 << INT0);

    avr.cpu.data[SREG] = 0x80; // SREG: I------- (enable interrupts)
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_INT0);
    assert_eq!(avr.cpu.cycles, 2);

    // Flag shouldn't be cleared, as the interrupt is sticky
    assert_eq!(data(&avr, EIFR), 1 << INT0);

    // But it will be cleared as soon as the pin goes high.
    avr.set_pin(port, 2, true);
    assert_eq!(data(&avr, EIFR), 0);
}

/// should generate a pin change interrupt when PB3 (PCINT3) goes high
#[test]
fn should_generate_a_pin_change_interrupt_when_pb3_goes_high() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(PCICR, 1 << PCIE0);
    avr.write_data(PCMSK0, 1 << PCINT3);

    avr.set_pin(port, 3, true);
    assert_eq!(data(&avr, PCIFR), 1 << PCIE0);

    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_PCINT0);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(data(&avr, PCIFR), 0);
}

/// should generate a pin change interrupt when PB3 (PCINT3) goes low
#[test]
fn should_generate_a_pin_change_interrupt_when_pb3_goes_low() {
    let (mut avr, port) = with(PORT_B);

    avr.set_pin(port, 3, true);
    avr.write_data(PCICR, 1 << PCIE0);
    avr.write_data(PCMSK0, 1 << PCINT3);
    assert_eq!(data(&avr, PCIFR), 0);

    avr.set_pin(port, 3, false);
    assert_eq!(data(&avr, PCIFR), 1 << PCIE0);

    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_PCINT0);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(data(&avr, PCIFR), 0);
}

/// should clear the interrupt flag when writing to PCIFR
#[test]
fn should_clear_the_interrupt_flag_when_writing_to_pcifr() {
    let (mut avr, port) = with(PORT_B);
    avr.write_data(PCICR, 1 << PCIE0);
    avr.write_data(PCMSK0, 1 << PCINT3);

    avr.set_pin(port, 3, true);
    assert_eq!(data(&avr, PCIFR), 1 << PCIE0);

    avr.write_data(PCIFR, 1 << PCIE0);
    assert_eq!(data(&avr, PCIFR), 0);
}
