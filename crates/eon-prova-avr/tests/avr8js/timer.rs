// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/timer.spec.ts`. Where the original watches the calls of `timerOverridePin`, these
//! tests look at what the calls are for: whether a timer drives the pin, and at which level.

use eon_prova_avr::{Avr, CompareConfig, TimerConfig, PORT_B, PORT_D, TIMER_0, TIMER_1, TIMER_2};

use crate::support::{data, program, run_instructions, run_to_address, word};

// CPU registers
const R1: u16 = 1;
const R17: u16 = 17;
const R18: u16 = 18;
const R19: u16 = 19;
const R20: u16 = 20;
const R21: u16 = 21;
const R22: u16 = 22;
const SREG: u16 = 95;

const PORTD: u16 = 0x2b;

// Timer 0 Registers
const TIFR0: u16 = 0x35;
const TCCR0A: u16 = 0x44;
const TCCR0B: u16 = 0x45;
const TCNT0: u16 = 0x46;
const OCR0A: u16 = 0x47;
const OCR0B: u16 = 0x48;
const TIMSK0: u16 = 0x6e;
const TIMSK1: u16 = 0x6f;

// Timer 1 Registers
const TIFR1: u16 = 0x36;
const TCCR1A: u16 = 0x80;
const TCCR1B: u16 = 0x81;
const TCCR1C: u16 = 0x82;
const TCNT1: u16 = 0x84;
const TCNT1H: u16 = 0x85;
const ICR1: u16 = 0x86;
const ICR1H: u16 = 0x87;
const OCR1A: u16 = 0x88;
const OCR1AH: u16 = 0x89;
const OCR1B: u16 = 0x8a;
const OCR1C: u16 = 0x8c;
const OCR1CH: u16 = 0x8d;

// Timer 2 Registers
const TCCR2B: u16 = 0xb1;
const TCNT2: u16 = 0xb2;

// Register bit names
const TOV0: u8 = 1;
const TOV1: u8 = 1;
const OCIE0A: u8 = 2;
const OCIE0B: u8 = 4;
const TOIE0: u8 = 1;
const OCF0A: u8 = 2;
const OCF0B: u8 = 4;
const OCF1A: u8 = 1 << 1;
const OCF1B: u8 = 1 << 2;
const OCF1C: u8 = 1 << 3;
const WGM00: u8 = 1;
const WGM10: u8 = 1;
const WGM01: u8 = 2;
const WGM11: u8 = 2;
const WGM12: u8 = 8;
const WGM13: u8 = 16;
const CS00: u8 = 1;
const CS01: u8 = 2;
const CS02: u8 = 4;
const CS10: u8 = 1;
const CS21: u8 = 2;
const CS22: u8 = 4;
const COM0B1: u8 = 1 << 5;
const COM1C0: u8 = 1 << 2;
const FOC0B: u8 = 1 << 6;
const FOC1C: u8 = 1 << 5;

const T0: u8 = 4; // PD4 on ATmega328p

const NOP: u16 = 0;

/// Timer 1 with the third compare unit that larger chips have.
const WITH_UNIT_C: TimerConfig = TimerConfig {
    compare: [
        TIMER_1.compare[0],
        TIMER_1.compare[1],
        CompareConfig {
            ocr: OCR1C,
            interrupt: 0,
            flag: OCF1C,
            enable: 0,
            port: PORT_B.port,
            pin: 3,
        },
    ],
    ..TIMER_1
};

fn with(flash: &[u16], config: TimerConfig) -> Avr {
    let mut avr = Avr::new(flash, 8192);
    avr.add_timer(config);
    avr
}

/// The level that a timer gives the pin, if one does.
fn timer_level(avr: &Avr, port: u8, pin: u8) -> Option<bool> {
    avr.ports.get(port)?.timer_level(pin)
}

/// Timer 0 with the flag bits of an `ATtiny85`.
fn attiny_bits() -> TimerConfig {
    let mut config = TimerConfig {
        overflow_flag: 2,
        overflow_enable: 2,
        ..TIMER_0
    };
    config.compare[0].flag = 2;
    config.compare[0].enable = 16;
    config.compare[1].flag = 8;
    config.compare[1].enable = 8;
    config
}

/// should update timer every tick when prescaler is 1
#[test]
fn should_update_timer_every_tick_when_prescaler_is_1() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 1);
}

/// should update timer every 64 ticks when prescaler is 3
#[test]
fn should_update_timer_every_64_ticks_when_prescaler_is_3() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCCR0B, CS01 | CS00); // Set prescaler to 64
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 1 + 64;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 1);
}

/// should not update timer if it has been disabled
#[test]
fn should_not_update_timer_if_it_has_been_disabled() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCCR0B, 0); // No prescaler (timer disabled)
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 100_000;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0); // TCNT should stay 0
}

/// should set the TOV flag when timer wraps above TOP value
#[test]
fn should_set_the_tov_flag_when_timer_wraps_above_top_value() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1

    avr.cpu.cycles = 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0xff);
    assert_eq!(data(&avr, TIFR0) & TOV0, 0);

    avr.cpu.cycles += 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0);
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
}

/// should set the TOV if timer overflows past TOP without reaching TOP
#[test]
fn should_set_the_tov_if_timer_overflows_past_top_without_reaching_top() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xfe);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0xfe);
    avr.cpu.cycles += 4;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0x2);
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
}

/// should clear the TOV flag when writing 1 to the TOV bit, and not trigger the interrupt
#[test]
fn should_clear_the_tov_flag_when_writing_1_to_the_tov_bit_and_not_trigger_the_interrupt() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
    avr.write_data(TIFR0, TOV0);
    assert_eq!(data(&avr, TIFR0) & TOV0, 0);
}

/// should set TOV if timer overflows in FAST PWM mode
#[test]
fn should_set_tov_if_timer_overflows_in_fast_pwm_mode() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.write_data(OCR0A, 0x7f);
    avr.write_data(TCCR0A, WGM01 | WGM00); // WGM: Fast PWM
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0);
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
}

/// should generate an overflow interrupt if timer overflows and interrupts enabled
#[test]
fn should_generate_an_overflow_interrupt_if_timer_overflows_and_interrupts_enabled() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.write_data(TIMSK0, TOIE0);
    avr.cpu.data[usize::from(SREG)] = 0x80; // SREG: I-------
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 2); // TCNT should be 2 (one tick above + 2 cycles for interrupt)
    assert_eq!(data(&avr, TIFR0) & TOV0, 0);
    assert_eq!(avr.cpu.pc, 0x20);
    assert_eq!(avr.cpu.cycles, 4);
}

/// should support overriding TIFR/TOV and TIMSK/TOIE bits (issue #64)
#[test]
fn should_support_overriding_tifr_tov_and_timsk_toie_bits() {
    let mut avr = with(&[0; 0x1000], attiny_bits());
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.write_data(TIMSK0, 2);
    avr.cpu.data[usize::from(SREG)] = 0x80; // SREG: I-------
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 2); // TCNT should be 2 (one tick above + 2 cycles for interrupt)
    assert_eq!(data(&avr, TIFR0) & 2, 0);
    assert_eq!(avr.cpu.pc, 0x20);
    assert_eq!(avr.cpu.cycles, 4);
}

/// should not generate an overflow interrupt when global interrupts disabled
#[test]
fn should_not_generate_an_overflow_interrupt_when_global_interrupts_disabled() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.data[usize::from(TIMSK0)] = TOIE0;
    avr.cpu.data[usize::from(SREG)] = 0x0; // SREG: --------
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should not generate an overflow interrupt when TOIE0 is clear
#[test]
fn should_not_generate_an_overflow_interrupt_when_toie0_is_clear() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.data[usize::from(TIMSK0)] = 0;
    avr.cpu.data[usize::from(SREG)] = 0x80; // SREG: I-------
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should set OCF0A/B flags when OCRA/B == 0 and the timer equals to OCRA (issue #74)
#[test]
fn should_set_ocf0a_b_flags_when_ocra_b_0_and_the_timer_equals_to_ocra() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xff);
    avr.write_data(OCR0A, 0x0);
    avr.write_data(OCR0B, 0x0);
    avr.write_data(TCCR0A, 0x0); // WGM: Normal
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0);
    assert_eq!(data(&avr, TIFR0) & (OCF0A | OCF0B), OCF0A | OCF0B);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should set the OCF1A flag when OCR1A == 120 and the timer overflowed past 120 in WGM mode 15 (issue #94)
#[test]
fn should_set_the_ocf1a_flag_when_ocr1a_120_and_the_timer_overflowed_past_120_in_wgm_mode_15() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCNT1, 118);
    avr.write_data(OCR1A, 120);
    avr.write_data(OCR1B, 4); // To avoid getting the OCF1B flag set
    avr.write_data(TCCR1A, WGM10 | WGM11); // WGM: Fast PWM
    avr.write_data(TCCR1B, WGM12 | WGM13 | CS10); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 5;
    avr.tick();
    assert_eq!(avr.read_data(TCNT1), 1);
    assert_eq!(data(&avr, TIFR1) & (OCF1A | OCF1B), OCF1A);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 5);
}

/// should set OCF0A flag when timer equals OCRA
#[test]
fn should_set_ocf0a_flag_when_timer_equals_ocra() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x10);
    avr.write_data(OCR0A, 0x11);
    avr.write_data(TCCR0A, 0x0); // WGM: Normal
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR0), OCF0A);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should reset the counter in CTC mode if it equals to OCRA
#[test]
fn should_reset_the_counter_in_ctc_mode_if_it_equals_to_ocra() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x10);
    avr.write_data(OCR0A, 0x11);
    avr.write_data(TCCR0A, WGM01); // WGM: CTC
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 3;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should not set the TOV bit when TOP < MAX in CTC mode (issue #75)
#[test]
fn should_not_set_the_tov_bit_when_top_max_in_ctc_mode() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x1e);
    avr.write_data(OCR0A, 0x1f);
    avr.write_data(TCCR0A, WGM01); // WGM: CTC
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles += 1;
    avr.tick();
    avr.cpu.cycles += 1;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0);
    assert_eq!(data(&avr, TIFR0) & TOV0, 0); // TOV0 clear
}

/// should set the TOV bit when TOP == MAX in CTC mode (issue #75)
#[test]
fn should_set_the_tov_bit_when_top_max_in_ctc_mode() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xfe);
    avr.write_data(OCR0A, 0xff);
    avr.write_data(TCCR0A, WGM01); // WGM: CTC
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();

    avr.cpu.cycles += 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0xff);
    assert_eq!(data(&avr, TIFR0) & TOV0, 0); // TOV clear

    avr.cpu.cycles += 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0);
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0); // TOV set
}

/// should not set the TOV bit twice on overflow (issue #80)
#[test]
fn should_not_set_the_tov_bit_twice_on_overflow() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0xfe);
    avr.write_data(OCR0A, 0xff);
    avr.write_data(TCCR0A, WGM01); // WGM: CTC
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1

    avr.cpu.cycles = 1;
    avr.tick();

    avr.cpu.cycles += 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0xff);
    assert_eq!(data(&avr, TIFR0) & TOV0, 0); // TOV clear

    avr.cpu.cycles += 1;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0);
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0); // TOV set
}

/// should set OCF0B flag when timer equals OCRB
#[test]
fn should_set_ocf0b_flag_when_timer_equals_ocrb() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x10);
    avr.write_data(OCR0B, 0x11);
    avr.write_data(TCCR0A, 0x0); // WGM: (Normal)
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR0), OCF0B);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should generate Timer Compare A interrupt when TCNT0 == TCNTA
#[test]
fn should_generate_timer_compare_a_interrupt_when_tcnt0_tcnta() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x20);
    avr.write_data(OCR0A, 0x21);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.write_data(TIMSK0, OCIE0A);
    avr.write_data(95, 0x80); // SREG: I-------
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0x23); // TCNT should be 0x23 (one tick above + 2 cycles for interrupt)
    assert_eq!(data(&avr, TIFR0) & OCF0A, 0);
    assert_eq!(avr.cpu.pc, 0x1c);
    assert_eq!(avr.cpu.cycles, 4);
}

/// should not generate Timer Compare A interrupt when OCIEA is disabled
#[test]
fn should_not_generate_timer_compare_a_interrupt_when_ociea_is_disabled() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x20);
    avr.write_data(OCR0A, 0x21);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.write_data(TIMSK0, 0);
    avr.write_data(95, 0x80); // SREG: I-------
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0x21);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should generate Timer Compare B interrupt when TCNT0 == TCNTB
#[test]
fn should_generate_timer_compare_b_interrupt_when_tcnt0_tcntb() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCNT0, 0x20);
    avr.write_data(OCR0B, 0x21);
    avr.write_data(TCCR0B, CS00); // Set prescaler to 1
    avr.write_data(TIMSK0, OCIE0B);
    avr.write_data(95, 0x80); // SREG: I-------
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    let tcnt = avr.read_data(TCNT0);
    assert_eq!(tcnt, 0x23); // TCNT should be 0x23 (0x23 + 2 cycles for interrupt)
    assert_eq!(data(&avr, TIFR0) & OCF0B, 0);
    assert_eq!(avr.cpu.pc, 0x1e);
    assert_eq!(avr.cpu.cycles, 4);
}

/// should not increment TCNT on the same cycle of TCNT write (issue #36)
#[test]
fn should_not_increment_tcnt_on_the_same_cycle_of_tcnt_write() {
    // At the end of this short program, R17 should contain 0x31. Verified against
    // a physical ATmega328p.
    let program = program(
        "
        LDI r16, 0x1    ; TCCR0B = 1 << CS00;
        OUT 0x25, r16
        LDI r16, 0x30   ; TCNT0 <- 0x30
        OUT 0x26, r16
        NOP
        IN r17, 0x26    ; r17 <- TCNT
        ",
    );
    let mut avr = with(&program.words, TIMER_0);
    run_instructions(&mut avr, program.lines.len());
    assert_eq!(data(&avr, R17), 0x31);
}

/// timer2 should count every 256 ticks when prescaler is 6 (issue #5)
#[test]
fn timer2_should_count_every_256_ticks_when_prescaler_is_6() {
    let mut avr = with(&[0; 0x1000], TIMER_2);
    avr.write_data(TCCR2B, CS22 | CS21); // Set prescaler to 256
    avr.cpu.cycles = 1;
    avr.tick();

    avr.cpu.cycles = 1 + 511;
    avr.tick();
    assert_eq!(avr.read_data(TCNT2), 1);

    avr.cpu.cycles = 1 + 512;
    avr.tick();
    assert_eq!(avr.read_data(TCNT2), 2);
}

/// should update TCNT as it is being read by a 2-cycle instruction (issue #40)
#[test]
fn should_update_tcnt_as_it_is_being_read_by_a_2_cycle_instruction() {
    let program = program(
        "
        LDI r16, 0x1      ; TCCR0B = 1 << CS00
        OUT 0x25, r16
        LDI r16, 0x0      ; TCNT0 <- 0
        OUT 0x26, r16
        NOP
        LDS r1, 0x46      ; r1 <- TCNT0 (2 cycles)
        ",
    );
    let mut avr = with(&program.words, TIMER_0);
    run_instructions(&mut avr, program.lines.len());
    assert_eq!(data(&avr, R1), 2);
}

/// should not start counting before the prescaler is first set (issue #41)
#[test]
fn should_not_start_counting_before_the_prescaler_is_first_set() {
    let program = program(
        "
        NOP
        NOP
        NOP
        NOP
        LDI r16, 0x1    ; TCCR2B = 1 << CS20;
        STS 0xb1, r16   ; Should start counting after this line
        NOP
        LDS r17, 0xb2   ; TCNT should equal 2 at this point
        ",
    );
    let mut avr = with(&program.words, TIMER_2);
    run_instructions(&mut avr, program.lines.len());
    assert_eq!(avr.read_data(R17), 2);
}

/// should not keep counting for one more instruction when the timer is disabled (issue #72)
#[test]
fn should_not_keep_counting_for_one_more_instruction_when_the_timer_is_disabled() {
    let program = program(
        "
        EOR r1, r1      ; r1 = 0;
        LDI r16, 0x1    ; TCCR2B = 1 << CS20;
        STS 0xb1, r16   ; Should start counting after this instruction,
        STS 0xb1, r1    ; and stop counting *after* this one.
        NOP
        LDS r17, 0xb2   ; TCNT2 should equal 2 at this point (not counting the NOP)
        ",
    );
    let mut avr = with(&program.words, TIMER_2);
    run_instructions(&mut avr, program.lines.len());
    assert_eq!(avr.read_data(R17), 2);
}

/// should clear OC0B pin when writing 1 to FOC0B
#[test]
fn should_clear_oc0b_pin_when_writing_1_to_foc0b() {
    let mut avr = with(&[0; 0x1000], TIMER_0);
    avr.write_data(TCCR0A, COM0B1);

    // Listen to Port B's internal callback
    let port = avr.add_port(PORT_D);

    avr.write_data(TCCR0B, FOC0B);

    assert_eq!(timer_level(&avr, port, 5), Some(false)); // Clear
}

/// should set OC0A on Compare Match, clear on Bottom (issue #78)
#[test]
fn should_set_oc0a_on_compare_match_clear_on_bottom() {
    let program = program(
        "
          LDI r16, 0xfc   ; TCNT0 = 0xfc;
          OUT 0x26, r16
          LDI r16, 0xfe   ; OCR0A = 0xfe;
          OUT 0x27, r16
          ; WGM: Fast PWM, enable OC0A mode 3 (set on Compare Match, clear on Bottom)
          LDI r16, 0xc3   ; TCCR0A = (1 << COM0A1) | (1 << COM0A0) | (1 << WGM01) | (1 << WGM00);
          OUT 0x24, r16
          LDI r16, 0x1    ; TCCR0B = 1 << CS00;
          OUT 0x25, r16

          NOP             ; TCNT is now 0xfd
        beforeMatch:
          NOP             ; TCNT is now 0xfe (Compare Match)
        afterMatch:
          NOP             ; TCNT is now 0xff
        beforeBottom:
          NOP             ; TCNT is now 0x00 (BOTTOM)
        afterBottom:
          NOP
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);

    run_to_address(&mut avr, program.labels["beforeMatch"]);
    assert_eq!(avr.read_data(TCNT0), 0xfd);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // OC0A: Enable

    run_to_address(&mut avr, program.labels["afterMatch"]);
    assert_eq!(avr.read_data(TCNT0), 0xfe);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // OC0A: Set

    run_to_address(&mut avr, program.labels["beforeBottom"]);
    assert_eq!(avr.read_data(TCNT0), 0xff);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // no change

    run_to_address(&mut avr, program.labels["afterBottom"]);
    assert_eq!(avr.read_data(TCNT0), 0x0);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // OC0A: Clear
}

/// should toggle OC0A on Compare Match when COM0An = 1 (issue #78)
#[test]
fn should_toggle_oc0a_on_compare_match_when_com0an_1() {
    let program = program(
        "
          LDI r16, 0xfc   ; TCNT0 = 0xfc;
          OUT 0x26, r16
          LDI r16, 0xfe   ; OCR0A = 0xfe;
          OUT 0x27, r16
          ; WGM: Fast PWM, enable OC0A mode 1 (Toggle)
          LDI r16, 0x43   ; TCCR0A = (1 << COM0A0) | (1 << WGM01) | (1 << WGM00);
          OUT 0x24, r16
          LDI r16, 0x09   ; TCCR0B = (1 << WGM02) | (1 << CS00);
          OUT 0x25, r16

          NOP             ; TCNT is now 0xfd
        beforeMatch:
          NOP             ; TCNT is now 0xfe (Compare Match, TOP)
        afterMatch:
          NOP             ; TCNT is now 0
        afterOverflow:
          NOP
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);

    run_to_address(&mut avr, program.labels["beforeMatch"]);
    assert_eq!(avr.read_data(TCNT0), 0xfd);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // OC0A: Enable

    run_to_address(&mut avr, program.labels["afterMatch"]);
    assert_eq!(avr.read_data(TCNT0), 0xfe);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // OC0A: Toggle

    run_to_address(&mut avr, program.labels["afterOverflow"]);
    assert_eq!(avr.read_data(TCNT0), 0);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // no change
}

/// should leave OC0A disconnected when COM0An = 1 and WGM02 = 0 (issue #78)
#[test]
fn should_leave_oc0a_disconnected_when_com0an_1_and_wgm02_0() {
    let program = program(
        "
          LDI r16, 0xfc   ; TCNT0 = 0xfc;
          OUT 0x26, r16
          LDI r16, 0xfe   ; OCR0A = 0xfe;
          OUT 0x27, r16
          ; WGM: Fast PWM mode 7, enable OC0A mode 1 (Toggle)
          LDI r16, 0x43   ; TCCR0A = (1 << COM0A0) | (1 << WGM01) | (1 << WGM00);
          OUT 0x24, r16
          LDI r16, 0x09   ; TCCR0B = (1 << WGM02) | (1 << CS00);
          OUT 0x25, r16

        beforeClearWGM02:
          LDI r16, 0x01   ; TCCR0B = (1 << CS00);
          OUT 0x25, r16

        afterClearWGM02:
          NOP
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);

    // First, run with the bit set and assert that the Pin Override was enabled (OC0A connected)
    run_to_address(&mut avr, program.labels["beforeClearWGM02"]);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // Enable

    // Now clear WGM02 and observe that Pin Override was disabled (OC0A disconnected)
    run_to_address(&mut avr, program.labels["afterClearWGM02"]);
    assert_eq!(timer_level(&avr, port, 6), None); // None
}

/// should count up to TOP, down to 0, and then set TOV flag
#[test]
fn should_count_up_to_top_down_to_0_and_then_set_tov_flag() {
    let program = program(
        "
        LDI r16, 0x3   ; OCR0A = 0x3;   // <- TOP value
        OUT 0x27, r16
        ; Set waveform generation mode (WGM) to PWM, Phase Correct, top OCR0A
        LDI r16, 0x1   ; TCCR0A = 1 << WGM00;
        OUT 0x24, r16
        LDI r16, 0x9   ; TCCR0B = (1 << WGM02) | (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0x2   ; TCNT0 = 0x2;
        OUT 0x26, r16

        IN r17, 0x26   ; TCNT0 will be 2
        IN r18, 0x26   ; TCNT0 will be 3
        IN r19, 0x26   ; TCNT0 will be 2
        IN r20, 0x26   ; TCNT0 will be 1
        IN r21, 0x26   ; TCNT0 will be 0
        IN r22, 0x26   ; TCNT0 will be 1 (end of test)
        ",
    );
    let mut avr = with(&program.words, TIMER_0);
    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(R17), 2);
    assert_eq!(avr.read_data(R18), 3);
    assert_eq!(avr.read_data(R19), 2);
    assert_eq!(avr.read_data(R20), 1);
    assert_eq!(avr.read_data(R21), 0);
    assert_eq!(avr.read_data(R22), 1);
    assert_eq!(data(&avr, TIFR0) & TOV0, TOV0);
}

/// should clear OC0A when TCNT0=OCR0A and counting up
#[test]
fn should_clear_oc0a_when_tcnt0_ocr0a_and_counting_up() {
    let program = program(
        "
        LDI r16, 0xfe   ; OCR0A = 0xfe;   // <- TOP value
        OUT 0x27, r16
        ; Set waveform generation mode (WGM) to PWM, Phase Correct
        LDI r16, 0x81   ; TCCR0A = (1 << COM0A1) | (1 << WGM00);
        OUT 0x24, r16
        LDI r16, 0x1   ; TCCR0B = (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0xfd   ; TCNT0 = 0xfd;
        OUT 0x26, r16

        NOP   ; TCNT0 will be 0xfe
        NOP   ; TCNT0 will be 0xff
        NOP   ; TCNT0 will be 0xfe again (end of test)
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);
    avr.write_data(PORTD, 1 << 6); // so that Enable differs from Clear

    let nops = program.words.iter().filter(|&&word| word == NOP).count();
    run_instructions(&mut avr, program.lines.len() - nops);

    assert_eq!(avr.read_data(TCNT0), 0xfd);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // Enable, at the level of PORT

    run_instructions(&mut avr, 1);
    assert_eq!(avr.read_data(TCNT0), 0xfe);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // Clear

    run_instructions(&mut avr, 1);
    assert_eq!(avr.read_data(TCNT0), 0xff);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // no change

    run_instructions(&mut avr, 1);
    assert_eq!(avr.read_data(TCNT0), 0xfe);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // Set
}

/// should toggle OC0A when TCNT0=OCR0A and COM0An=1 (issue #78)
#[test]
fn should_toggle_oc0a_when_tcnt0_ocr0a_and_com0an_1() {
    let program = program(
        "
          LDI r16, 0xfe   ; OCR0A = 0xfe;   // <- TOP value
          OUT 0x27, r16
          ; Set waveform generation mode (WGM) to PWM, Phase Correct (mode 5)
          LDI r16, 0x41   ; TCCR0A = (1 << COM0A0) | (1 << WGM00);
          OUT 0x24, r16
          LDI r16, 0x09   ; TCCR0B = (1 << WGM02) | (1 << CS00);
          OUT 0x25, r16
          LDI r16, 0xfd   ; TCNT0 = 0xfd;
          OUT 0x26, r16

        beforeMatch:
          NOP             ; TCNT0 will be 0xfe
        afterMatch:
          NOP
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);

    run_to_address(&mut avr, program.labels["beforeMatch"]);
    assert_eq!(avr.read_data(TCNT0), 0xfd);
    assert_eq!(timer_level(&avr, port, 6), Some(false)); // Enable

    run_to_address(&mut avr, program.labels["afterMatch"]);
    assert_eq!(avr.read_data(TCNT0), 0xfe);
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // Toggle
}

/// should leave OC0A disconnected TCNT0=OCR0A and COM0An=1 in WGM mode 1 (issue #78)
#[test]
fn should_leave_oc0a_disconnected_tcnt0_ocr0a_and_com0an_1_in_wgm_mode_1() {
    let program = program(
        "
        LDI r16, 0xfe   ; OCR0A = 0xfe;   // <- TOP value
        OUT 0x27, r16
        ; Set waveform generation mode (WGM) to PWM, Phase Correct (mode 1)
        LDI r16, 0x41   ; TCCR0A = (1 << COM0A0) | (1 << WGM00);
        OUT 0x24, r16
        LDI r16, 0x01   ; TCCR0B = (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0xfd   ; TCNT0 = 0xfd;
        OUT 0x26, r16
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);

    run_instructions(&mut avr, program.lines.len());

    // Assert that the pin callback wasn't called (thus it's disconnected)
    assert_eq!(timer_level(&avr, port, 6), None); // never taken
}

/// should not miss Compare Match when executing multi-cycle instruction (issue #79)
#[test]
fn should_not_miss_compare_match_when_executing_multi_cycle_instruction() {
    let program = program(
        "
        LDI r16, 0x10   ; OCR0A = 0x10;   // <- TOP value
        OUT 0x27, r16
        ; Set waveform generation mode (WGM) to normal, enable OC0A (Set on match)
        LDI r16, 0xc0   ; TCCR0A = (1 << COM0A1) | (1 << COM0A0);
        OUT 0x24, r16
        LDI r16, 0x1    ; TCCR0B = (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0xf    ; TCNT0 = 0xf;
        OUT 0x26, r16
        RJMP 1          ; TCNT0 will be 0x11 (RJMP takes 2 cycles)
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    // Listen to Port D's internal callback
    let port = avr.add_port(PORT_D);

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(TCNT0), 0x11);

    // Verify that Compare Match has occurred and set the OC0A pin (PD6 on ATmega328p)
    assert_eq!(timer_level(&avr, port, 6), Some(true)); // Enable, then Set
}

/// should only update OCR0A when TCNT0=TOP in PWM Phase Correct mode (issue #76)
#[test]
fn should_only_update_ocr0a_when_tcnt0_top_in_pwm_phase_correct_mode() {
    let program = program(
        "
        LDI r16, 0x4   ; OCR0A = 0x4;
        OUT 0x27, r16
        ; Set waveform generation mode (WGM) to PWM, Phase Correct
        LDI r16, 0x01   ; TCCR0A = (1 << WGM00);
        OUT 0x24, r16
        LDI r16, 0x09   ; TCCR0B = (1 << WGM02) | (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0x0   ; TCNT0 = 0x0;
        OUT 0x26, r16

        LDI r16, 0x2    ; OCR0A = 0x2; // TCNT0 should read 0x0
        OUT 0x27, r16   ; // TCNT0 should read 0x1
        NOP             ; // TCNT0 should read 0x2
        NOP             ; // TCNT0 should read 0x3
        IN r17, 0x26    ; R17 = TCNT;  // TCNT0 should read 0x4 (that's old OCR0A / TOP)
        NOP             ; // TCNT0 should read 0x3
        NOP             ; // TCNT0 should read 0x2
        NOP             ; // TCNT0 should read 0x1
        NOP             ; // TCNT0 should read 0x0
        NOP             ; // TCNT0 should read 0x1
        NOP             ; // TCNT0 should read 0x2
        IN r18, 0x26    ; R18 = TCNT; // TCNT0 should read 0x1
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(R17), 0x4);
    assert_eq!(avr.read_data(R18), 0x1);
}

/// should update OCR0A when TCNT0=TOP and TOP=0 in PWM Phase Correct mode (issue #119)
#[test]
fn should_update_ocr0a_when_tcnt0_top_and_top_0_in_pwm_phase_correct_mode() {
    let program = program(
        "
        ; Set waveform generation mode (WGM) to PWM, Phase Correct
        LDI r16, 0x01   ; TCCR0A = (1 << WGM00);
        OUT 0x24, r16
        LDI r16, 0x09   ; TCCR0B = (1 << WGM02) | (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0x0   ; TCNT0 = 0x0;
        OUT 0x26, r16

        IN r17, 0x26    ; R17 = TCNT; // TCNT0 should read 0x0
        IN r18, 0x26    ; R18 = TCNT; // TCNT0 should read 0x0
        LDI r16, 0x2    ; OCR0A = 0x2; // TCNT0 should read 0x1
        OUT 0x27, r16   ; // TCNT0 should read 0x1
        NOP             ; // TCNT0 should read 0x2
        IN r19, 0x26    ; R19 = TCNT; // TCNT0 should read 0x1
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(R17), 0);
    assert_eq!(avr.read_data(R18), 0);
    assert_eq!(avr.read_data(R19), 0x1);
}

/// should not overrun when TOP < current value in Phase Correct mode (issue #119)
#[test]
fn should_not_overrun_when_top_current_value_in_phase_correct_mode() {
    let program = program(
        "
        ; Set waveform generation mode (WGM) to PWM, Phase Correct
        LDI r16, 0x01   ; TCCR0A = (1 << WGM00);
        OUT 0x24, r16
        LDI r16, 0x09   ; TCCR0B = (1 << WGM02) | (1 << CS00);
        OUT 0x25, r16
        LDI r16, 0xff   ; TCNT0 = 0xff;
        OUT 0x26, r16

        IN r17, 0x26    ; R17 = TCNT; // TCNT0 should read 255
        ",
    );

    let mut avr = with(&program.words, TIMER_0);

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(R17), 255);
    assert_eq!(avr.timers[0].counter(&avr.cpu), 0); // TCNT should wrap
}

/// should increment 16-bit TCNT by 1
#[test]
fn should_increment_16_bit_tcnt_by_1() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCNT1H, 0x22); // TCNT1 <- 0x2233
    avr.write_data(TCNT1, 0x33); // ...
    let low = avr.read_data(TCNT1);
    let high = avr.read_data(TCNT1H);
    assert_eq!(u16::from_le_bytes([low, high]), 0x2233);
    avr.write_data(TCCR1A, 0x0); // WGM: Normal
    avr.write_data(TCCR1B, CS10); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    avr.read_data(TCNT1);
    assert_eq!(word(&avr, usize::from(TCNT1)), 0x2234); // TCNT1 should increment
}

/// should set OCF1A flag when timer equals OCRA (16 bit mode)
#[test]
fn should_set_ocf1a_flag_when_timer_equals_ocra_16_bit_mode() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCNT1H, 0x10); // TCNT1 <- 0x10ee
    avr.write_data(TCNT1, 0xee); // ...
    avr.write_data(OCR1AH, 0x10); // OCR1 <- 0x10ef
    avr.write_data(OCR1A, 0xef); // ...
    avr.write_data(TCCR1A, 0x0); // WGM: Normal
    avr.write_data(TCCR1B, CS10); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR1), OCF1A); // TIFR1 should have OCF1A bit on
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should set OCF1C flag when timer equals OCRC
#[test]
fn should_set_ocf1c_flag_when_timer_equals_ocrc() {
    let mut avr = with(&[0; 0x1000], WITH_UNIT_C);
    avr.write_data(TCNT1H, 0);
    avr.write_data(TCNT1, 0x10);
    avr.write_data(OCR1C, 0x11);
    avr.write_data(OCR1CH, 0x11);
    avr.write_data(TCCR1A, 0x0); // WGM: (Normal)
    avr.write_data(TCCR1B, CS00); // Set prescaler to 1
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(data(&avr, TIFR1), OCF1C);
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should generate an overflow interrupt if timer overflows and interrupts enabled
#[test]
fn should_generate_an_overflow_interrupt_if_timer_overflows_and_interrupts_enabled_2() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCCR1A, 0x3); // TCCR1A <- WGM10 | WGM11 (Fast PWM, 10-bit)
    avr.write_data(TCCR1B, 0x9); // TCCR1B <- WGM12 | CS10
    avr.write_data(TIMSK1, 0x1); // TIMSK1: TOIE1
    avr.cpu.data[usize::from(SREG)] = 0x80; // SREG: I-------
    avr.write_data(TCNT1H, 0x3); // TCNT1 <- 0x3ff
    avr.cpu.cycles = 1;
    avr.tick();
    avr.write_data(TCNT1, 0xff); // ...
    avr.cpu.cycles += 1; // This cycle shouldn't be counted
    avr.tick();
    avr.cpu.cycles += 1;
    avr.tick(); // This is where we cause the overflow
    avr.read_data(TCNT1); // Refresh TCNT1
    assert_eq!(word(&avr, usize::from(TCNT1)), 2);
    assert_eq!(data(&avr, TIFR1) & TOV1, 0);
    assert_eq!(avr.cpu.pc, 0x1a);
    assert_eq!(avr.cpu.cycles, 5);
}

/// should reset the timer once it reaches ICR value in mode 12
#[test]
fn should_reset_the_timer_once_it_reaches_icr_value_in_mode_12() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCNT1H, 0x50); // TCNT1 <- 0x500f
    avr.write_data(TCNT1, 0x0f); // ...
    avr.write_data(ICR1H, 0x50); // ICR1 <- 0x5010
    avr.write_data(ICR1, 0x10); // ...
    avr.write_data(TCCR1B, WGM13 | WGM12 | CS10); // Set prescaler to 1, WGM: CTC
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 3; // 2 cycles should increment timer twice, beyond ICR1
    avr.tick();
    avr.read_data(TCNT1); // Refresh TCNT1
    assert_eq!(word(&avr, usize::from(TCNT1)), 0); // TCNT should be 0
    assert_eq!(data(&avr, TIFR1) & TOV1, 0);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should not update the high byte of TCNT if written after the low byte (issue #37)
#[test]
fn should_not_update_the_high_byte_of_tcnt_if_written_after_the_low_byte() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCNT1, 0x22);
    avr.write_data(TCNT1H, 0x55);
    avr.cpu.cycles = 1;
    avr.tick();
    let low = avr.read_data(TCNT1);
    let high = avr.read_data(TCNT1H);
    assert_eq!(u16::from_le_bytes([low, high]), 0x22);
}

/// reading from TCNT1H before TCNT1L should return old value (issue #37)
#[test]
fn reading_from_tcnt1h_before_tcnt1l_should_return_old_value() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCNT1H, 0xff);
    avr.write_data(TCNT1, 0xff);
    avr.write_data(TCCR1B, WGM12 | CS10); // Set prescaler to 1, WGM: CTC
    avr.cpu.cycles = 1;
    avr.tick();
    avr.cpu.cycles = 2;
    avr.tick();
    // We read the high byte before the low byte, so the high byte should still have
    // the previous value:
    let high = avr.read_data(TCNT1H);
    let low = avr.read_data(TCNT1);
    assert_eq!(u16::from_le_bytes([low, high]), 0xff00);
}

/// should toggle OC1B on Compare Match
#[test]
fn should_toggle_oc1b_on_compare_match() {
    let program = program(
        "
        ; Set waveform generation mode (WGM) to Normal, top 0xFFFF
        LDI r16, 0x10   ; TCCR1A = (1 << COM1B0);
        STS 0x80, r16
        LDI r16, 0x1    ; TCCR1B = (1 << CS00);
        STS 0x81, r16
        LDI r16, 0x0    ; OCR1BH = 0x0;
        STS 0x8B, r16
        LDI r16, 0x4a   ; OCR1BL = 0x4a;
        STS 0x8A, r16
        LDI r16, 0x0    ; TCNT1H = 0x0;
        STS 0x85, r16
        LDI r16, 0x49   ; TCNT1L = 0x49;
        STS 0x84, r16

        NOP   ; TCNT1 will be 0x49
        NOP   ; TCNT1 will be 0x4a
        ",
    );

    let mut avr = with(&program.words, TIMER_1);

    // Listen to Port B's internal callback
    let port = avr.add_port(PORT_B);

    let nops = program.words.iter().filter(|&&word| word == NOP).count();
    run_instructions(&mut avr, program.lines.len() - nops);

    assert_eq!(avr.read_data(TCNT1), 0x49);
    assert_eq!(timer_level(&avr, port, 2), Some(false)); // Enable

    run_instructions(&mut avr, 1);
    assert_eq!(avr.read_data(TCNT1), 0x4a);
    assert_eq!(timer_level(&avr, port, 2), Some(true)); // Toggle
}

/// should toggle OC1C on Compare Match
#[test]
fn should_toggle_oc1c_on_compare_match() {
    let program = program(&format!(
        "
        ; Set waveform generation mode (WGM) to Normal, top 0xFFFF
        LDI r16, 0x04   ; TCCR1A = (1 << COM1C0);
        STS {TCCR1A}, r16
        LDI r16, 0x1    ; TCCR1B = (1 << CS00);
        STS {TCCR1B}, r16
        LDI r16, 0x0    ; OCR1CH = 0x0;
        STS {OCR1CH}, r16
        LDI r16, 0x4a   ; OCR1C = 0x4a;
        STS {OCR1C}, r16
        LDI r16, 0x0    ; TCNT1H = 0x0;
        STS {TCNT1H}, r16
        LDI r16, 0x49   ; TCNT1 = 0x49;
        STS {TCNT1}, r16

        NOP   ; TCNT1 will be 0x49
        NOP   ; TCNT1 will be 0x4a
        "
    ));

    let mut avr = with(&program.words, WITH_UNIT_C);

    // Listen to Port B's internal callback
    let port = avr.add_port(PORT_B);

    let nops = program.words.iter().filter(|&&word| word == NOP).count();
    run_instructions(&mut avr, program.lines.len() - nops);

    assert_eq!(avr.read_data(TCNT1), 0x49);
    assert_eq!(timer_level(&avr, port, 3), Some(false)); // Enable

    run_instructions(&mut avr, 1);
    assert_eq!(avr.read_data(TCNT1), 0x4a);
    assert_eq!(timer_level(&avr, port, 3), Some(true)); // Toggle
}

/// should toggle OC1C on when writing 1 to FOC1C
#[test]
fn should_toggle_oc1c_on_when_writing_1_to_foc1c() {
    let mut avr = with(&[0; 0x1000], WITH_UNIT_C);
    avr.write_data(TCCR1A, COM1C0);

    // Listen to Port B's internal callback
    let port = avr.add_port(PORT_B);

    avr.write_data(TCCR1C, FOC1C);

    assert_eq!(timer_level(&avr, port, 3), Some(true)); // Toggle
}

/// should not toggle OC1C on when writing 1 to FOC1C in PWM mode
#[test]
fn should_not_toggle_oc1c_on_when_writing_1_to_foc1c_in_pwm_mode() {
    let mut avr = with(&[0; 0x1000], WITH_UNIT_C);
    avr.write_data(TCCR1A, COM1C0 | WGM11);

    // Listen to Port B's internal callback
    let port = avr.add_port(PORT_B);

    avr.write_data(TCCR1C, FOC1C);

    assert_eq!(timer_level(&avr, port, 3), None); // never taken
}

/// should only update OCR1A when TCNT1=BOTTOM in PWM Phase/Frequency Correct mode (issue #76)
#[test]
fn should_only_update_ocr1a_when_tcnt1_bottom_in_pwm_phase_frequency_correct_mode() {
    let program = program(
        "
        LDI r16, 0x0    ; OCR1AH = 0x0;
        STS 0x89, r16
        LDI r16, 0x4   ; OCR1AL = 0x4;
        STS 0x88, r16
        ; Set waveform generation mode (WGM) to PWM Phase/Frequency Correct mode (9)
        LDI r16, 0x01   ; TCCR1A = (1 << WGM10);
        STS 0x80, r16
        LDI r16, 0x11   ; TCCR1B = (1 << WGM13) | (1 << CS00);
        STS 0x81, r16
        LDI r16, 0x0    ; TCNT1H = 0x0;
        STS 0x85, r16
        LDI r16, 0x0    ; TCNT1L = 0x0;
        STS 0x84, r16

        LDI r16, 0x8   ; OCR1AL = 0x8; // TCNT1 should read 0x0
        STS 0x88, r16  ; // TCNT1 should read 0x2 (going up)
        LDS r17, 0x84  ; // TCNT1 should read 0x4 (going down)
        LDS r18, 0x84  ; // TCNT1 should read 0x2 (going down)
        NOP            ; // TCNT1 should read 0x0 (going up)
        NOP            ; // TCNT1 should read 0x1 (going up)
        NOP            ; // TCNT1 should read 0x2 (going up)
        NOP            ; // TCNT1 should read 0x3 (going up)
        NOP            ; // TCNT1 should read 0x4 (going up)
        NOP            ; // TCNT1 should read 0x5 (going up)
        LDS r19, 0x84  ; // TCNT1 should read 0x6 (going up)
        NOP            ; // TCNT1 should read 0x8 (going up)
        LDS r20, 0x84  ; // TCNT1 should read 0x7 (going up)
        ",
    );

    let mut avr = with(&program.words, TIMER_1);

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(R17), 0x4);
    assert_eq!(avr.read_data(R18), 0x2);
    assert_eq!(avr.read_data(R19), 0x6);
    assert_eq!(avr.read_data(R20), 0x7);
}

/// should update OCR1A when setting TCNT to 0 (issue #111)
#[test]
fn should_update_ocr1a_when_setting_tcnt_to_0() {
    let program = program(
        "
        CLR r1          ; r1 is our zero register
        LDI r16, 0x0    ; OCR1AH = 0x0;
        STS 0x89, r1
        LDI r16, 0x8    ; OCR1AL = 0x8;
        STS 0x88, r16
        ; Set waveform generation mode (WGM) to PWM Phase/Frequency Correct mode (9)
        LDI r16, 0x01   ; TCCR1A = (1 << WGM10);
        STS 0x80, r16
        LDI r16, 0x11   ; TCCR1B = (1 << WGM13) | (1 << CS00);
        STS 0x81, r16
        STS 0x85, r1    ; TCNT1H = 0x0;
        STS 0x84, r1    ; TCNT1L = 0x0;

        LDI r16, 0x5   ; OCR1AL = 0x5; // TCNT1 should read 0x0
        STS 0x88, r16  ; // TCNT1 should read 0x2 (going up)
        STS 0x84, r1   ; TCNT1L = 0x0;
        LDS r17, 0x84  ; // TCNT1 should read 0x1 (going up)
        LDS r18, 0x84  ; // TCNT1 should read 0x3 (going up)
        LDS r19, 0x84  ; // TCNT1 should read 0x5 (going down)
        LDS r20, 0x84  ; // TCNT1 should read 0x3 (going down)
        ",
    );

    let mut avr = with(&program.words, TIMER_1);

    run_instructions(&mut avr, program.lines.len());

    assert_eq!(avr.read_data(R17), 0x1);
    assert_eq!(avr.read_data(R18), 0x3);
    assert_eq!(avr.read_data(R19), 0x5);
    assert_eq!(avr.read_data(R20), 0x3);
}

/// should mask the unused bits of OCR1A when using fixed top values
#[test]
fn should_mask_the_unused_bits_of_ocr1a_when_using_fixed_top_values() {
    let mut avr = with(&[0; 0x1000], TIMER_1);
    avr.write_data(TCCR1A, WGM10 | WGM11); // WGM: FastPWM, top 0x3ff
    avr.write_data(TCCR1B, WGM12);
    avr.write_data(OCR1AH, 0xff);
    avr.write_data(OCR1A, 0xff);
    assert_eq!(avr.read_data(OCR1A), 0xff);
    assert_eq!(avr.read_data(OCR1AH), 0x03);
}

/// should count on the falling edge of T0 when CS=110
#[test]
fn should_count_on_the_falling_edge_of_t0_when_cs_110() {
    let mut avr = Avr::new(&[0; 0x1000], 8192);
    let port = avr.add_port(PORT_D);
    avr.add_timer(TIMER_0);
    avr.write_data(TCCR0B, CS02 | CS01); // Count on falling edge
    avr.cpu.cycles = 1;
    avr.tick();

    avr.set_pin(port, T0, true); // Rising edge
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 0);

    avr.set_pin(port, T0, false); // Falling edge
    avr.cpu.cycles = 3;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 1);
}

/// should count on the rising edge of T0 when CS=111
#[test]
fn should_count_on_the_rising_edge_of_t0_when_cs_111() {
    let mut avr = Avr::new(&[0; 0x1000], 8192);
    let port = avr.add_port(PORT_D);
    avr.add_timer(TIMER_0);
    avr.write_data(TCCR0B, CS02 | CS01 | CS00); // Count on rising edge
    avr.cpu.cycles = 1;
    avr.tick();

    avr.set_pin(port, T0, true); // Rising edge
    avr.cpu.cycles = 2;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 1);

    avr.set_pin(port, T0, false); // Falling edge
    avr.cpu.cycles = 3;
    avr.tick();
    assert_eq!(avr.read_data(TCNT0), 1);
}
