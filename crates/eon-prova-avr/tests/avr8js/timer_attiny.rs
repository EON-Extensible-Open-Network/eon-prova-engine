// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/timer-attiny.spec.ts`.

use eon_prova_avr::{Avr, PortConfig, TINY_TIMER_1};

use crate::support::{data, SREG};

// The registers and bits of `attinyTimer1Config`.
const TCCR1: u16 = 0x50;
const TCNT1: u16 = 0x4f;
const OCR1A: u16 = 0x4e;
const OCR1B: u16 = 0x4b;
const OCR1C: u16 = 0x4d;
const TIFR: u16 = 0x58;
const TIMSK: u16 = 0x59;

const TOV1: u8 = 1 << 2;
const OCF1A: u8 = 1 << 6;
const OCF1B: u8 = 1 << 5;
const OCIE1A: u8 = 1 << 6;

const CTC1: u8 = 1 << 7;
const CS10: u8 = 1;
const CS13: u8 = 1 << 3;

fn create_timer() -> Avr {
    let mut avr = Avr::new(&[0; 0x1000], 8192);
    avr.add_port(PortConfig::new(0x36));
    avr.add_tiny_timer(TINY_TIMER_1);
    avr
}

/// `cpu.cycles = cycles; cpu.tick()`.
fn tick_at(avr: &mut Avr, cycles: u64) {
    avr.cpu.cycles = cycles;
    avr.tick();
}

/// should update timer every tick when prescaler is 1 (CS=1)
#[test]
fn should_update_timer_every_tick_when_prescaler_is_1_cs_1() {
    let mut avr = create_timer();
    avr.write_data(TCCR1, CS10);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 2);
    assert_eq!(avr.read_data(TCNT1), 1);
}

/// should update timer every 128 ticks when prescaler is 128 (CS=8)
#[test]
fn should_update_timer_every_128_ticks_when_prescaler_is_128_cs_8() {
    let mut avr = create_timer();
    avr.write_data(TCCR1, CS13);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 1 + 128);
    assert_eq!(avr.read_data(TCNT1), 1);
}

/// should not update timer when disabled (CS=0)
#[test]
fn should_not_update_timer_when_disabled_cs_0() {
    let mut avr = create_timer();
    avr.write_data(TCCR1, 0);
    tick_at(&mut avr, 100_000);
    assert_eq!(avr.read_data(TCNT1), 0);
}

/// should clear timer on OCR1C match when CTC1 is set
#[test]
fn should_clear_timer_on_ocr1c_match_when_ctc1_is_set() {
    let mut avr = create_timer();
    avr.write_data(OCR1C, 9);
    avr.write_data(TCCR1, CTC1 | CS10);
    avr.write_data(TCNT1, 8);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 1 + 3);
    assert_eq!(avr.read_data(TCNT1), 1);
}

/// should set TOV1 when timer overflows past OCR1C
#[test]
fn should_set_tov1_when_timer_overflows_past_ocr1c() {
    let mut avr = create_timer();
    avr.write_data(OCR1C, 9);
    avr.write_data(TCNT1, 9);
    avr.write_data(TCCR1, CTC1 | CS10);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 2);
    assert_eq!(avr.read_data(TCNT1), 0);
    assert_eq!(data(&avr, TIFR) & TOV1, TOV1);
}

/// should set OCF1A when timer matches OCR1A
#[test]
fn should_set_ocf1a_when_timer_matches_ocr1a() {
    let mut avr = create_timer();
    avr.write_data(OCR1C, 249);
    avr.write_data(OCR1A, 5);
    avr.write_data(TCCR1, CTC1 | CS10);
    avr.write_data(TCNT1, 4);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 3);
    assert_eq!(data(&avr, TIFR) & OCF1A, OCF1A);
}

/// should set OCF1B when timer matches OCR1B
#[test]
fn should_set_ocf1b_when_timer_matches_ocr1b() {
    let mut avr = create_timer();
    avr.write_data(OCR1C, 249);
    avr.write_data(OCR1B, 10);
    avr.write_data(TCCR1, CTC1 | CS10);
    avr.write_data(TCNT1, 9);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 3);
    assert_eq!(data(&avr, TIFR) & OCF1B, OCF1B);
}

/// should fire COMPA interrupt when enabled
#[test]
fn should_fire_compa_interrupt_when_enabled() {
    let mut avr = create_timer();
    avr.write_data(OCR1C, 249);
    avr.write_data(OCR1A, 0);
    avr.write_data(TCCR1, CTC1 | CS10);
    avr.write_data(TCNT1, 248);
    avr.write_data(TIMSK, OCIE1A);
    avr.cpu.data[SREG] = 0x80;
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 3);
    assert_eq!(avr.cpu.pc, 0x03);
}

/// should overflow after a full period with prescaler 128
#[test]
fn should_overflow_after_a_full_period_with_prescaler_128() {
    let mut avr = create_timer();
    avr.write_data(TCCR1, CTC1 | CS13);
    avr.write_data(OCR1C, 249);
    avr.write_data(TIMSK, OCIE1A);
    avr.cpu.data[SREG] = 0x80;

    // Full timer period: 250 * 128 = 32000 cycles
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 32001);

    assert_ne!(data(&avr, TIFR) & TOV1, 0);
}

/// should clear TOV1 by writing 1 to TIFR
#[test]
fn should_clear_tov1_by_writing_1_to_tifr() {
    let mut avr = create_timer();
    avr.write_data(OCR1C, 9);
    avr.write_data(TCNT1, 9);
    avr.write_data(TCCR1, CTC1 | CS10);
    tick_at(&mut avr, 1);
    tick_at(&mut avr, 2);
    assert_eq!(data(&avr, TIFR) & TOV1, TOV1);
    avr.write_data(TIFR, TOV1);
    assert_eq!(data(&avr, TIFR) & TOV1, 0);
}
