// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/adc.spec.ts`.
//! The spy on `onADCRead` is here the signal that a conversion begins.

use eon_prova_avr::{AdcInput, Avr, Signal, ADC};

use crate::support::{outputs, program, run_instructions, run_to_break, word};

const ADMUX: u16 = 0x7c;
const REFS0: u8 = 1 << 6;

const ADCSRA: u16 = 0x7a;
const ADEN: u8 = 1 << 7;
const ADSC: u8 = 1 << 6;
const ADPS0: u8 = 1 << 0;
const ADPS1: u8 = 1 << 1;
const ADPS2: u8 = 1 << 2;

const ADCH: u16 = 0x79;
const ADCL: u16 = 0x78;

/// r16 and, behind it, r17.
const R16: usize = 16;

/// A chip with the program and an ADC with 2.56 volts on channel 0: 2.56/5*1024 = 524.
fn with(flash: &[u16]) -> Avr {
    let mut avr = Avr::new(flash, 8192);
    avr.add_adc(ADC);
    let Some(adc) = &mut avr.adc else {
        panic!("no ADC");
    };
    adc.channel_values[0] = 2.56;
    avr
}

/// The inputs `onADCRead` would have got.
fn reads(avr: &mut Avr) -> Vec<AdcInput> {
    let input = |signal| match signal {
        Signal::AdcStarted(input) => Some(input),
        _ => None,
    };
    outputs(avr)
        .into_iter()
        .filter_map(|output| input(output.signal))
        .collect()
}

/// should successfuly perform an ADC conversion
#[test]
fn should_successfuly_perform_an_adc_conversion() {
    let source = format!(
        "
    ; register addresses
    _REPLACE ADMUX, {ADMUX}
    _REPLACE ADCSRA, {ADCSRA}
    _REPLACE ADCH, {ADCH}
    _REPLACE ADCL, {ADCL}

    ; Configure mux - channel 0, reference: AVCC with external capacitor at AREF pin
    ldi r24, {}
    sts ADMUX, r24

    ; Start conversion with 128 prescaler
    ldi r24, {}
    sts ADCSRA, r24

    ; Wait until conversion is complete
  waitComplete:
    lds r24, {ADCSRA}
    andi r24, {ADSC}
    brne waitComplete

    ; Read the result
    lds r16, {ADCL}
    lds r17, {ADCH}

    break
  ",
        REFS0,
        ADEN | ADSC | ADPS0 | ADPS1 | ADPS2
    );
    let mut avr = with(&program(&source).words);

    // Setup
    run_instructions(&mut avr, 4);
    assert_eq!(reads(&mut avr), [AdcInput::SingleEnded(0)]);

    // Run the "waitComplete" loop for a few cycles
    run_instructions(&mut avr, 12);

    avr.cpu.cycles += 128 * 25; // skip to the end of the conversion
    avr.tick();

    // Now read the result
    run_instructions(&mut avr, 5);

    assert_eq!(word(&avr, R16), 524); // 2.56 volts - see above
}

/// should read 0 when the ADC peripheral is not enabled
#[test]
fn should_read_0_when_the_adc_peripheral_is_not_enabled() {
    // This behavior was verified on real hardware by the authors of avr8js.
    let source = format!(
        "
    ; register addresses
    _REPLACE ADMUX, {ADMUX}
    _REPLACE ADCSRA, {ADCSRA}
    _REPLACE ADCH, {ADCH}
    _REPLACE ADCL, {ADCL}

    ; Load some initial value into r16/r17 to make sure we actually read 0 later
    ldi r16, 0xff
    ldi r17, 0xff

    ; Configure mux - channel 0, reference: AVCC with external capacitor at AREF pin
    ldi r24, {}
    sts ADMUX, r24

    ; Start conversion with 128 prescaler, but without enabling the ADC
    ldi r24, {}
    sts ADCSRA, r24

    ; Wait until conversion is complete
  waitComplete:
    lds r24, {ADCSRA}
    andi r24, {ADSC}
    brne waitComplete

    ; Read the result
    lds r16, {ADCL}
    lds r17, {ADCH}

    break
  ",
        REFS0,
        ADSC | ADPS0 | ADPS1 | ADPS2
    );
    let mut avr = with(&program(&source).words);

    // Setup
    run_instructions(&mut avr, 6);
    assert!(reads(&mut avr).is_empty());

    // Run the "waitComplete" loop for a few cycles
    run_instructions(&mut avr, 12);

    avr.cpu.cycles += 128 * 25; // skip to the end of the conversion
    avr.tick();

    // Now read the result
    run_to_break(&mut avr, |_| {});

    assert_eq!(word(&avr, R16), 0); // We should read 0 since the ADC hasn't been enabled
}
