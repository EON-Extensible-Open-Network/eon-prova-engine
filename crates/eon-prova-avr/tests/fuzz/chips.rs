// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The chips of a case: the two of `tests/pokes`, and processors of any size with some peripherals.

use eon_prova_avr::{
    AdcConfig, AdcInput, AdcReference, Avr, ClockConfig, CompareConfig, EepromConfig,
    PinChangeInterrupt, PortConfig, TimerConfig, WatchdogConfig, ADC, CLOCK, EEPROM, PORT_B,
    PORT_C, PORT_D, SPI, TIMER_0, TIMER_1, TIMER_2, TINY_TIMER_1, TWI, USART_0, WATCHDOG,
};

use crate::rng::Random;

pub const HZ: u32 = 16_000_000;

/// I/O registers, as data addresses.
pub const ATMEGA328P: [u16; 73] = [
    0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x35, 0x36, 0x37, 0x3b, 0x3c, 0x3d, 0x3f,
    0x40, 0x41, 0x42, 0x44, 0x45, 0x46, 0x47, 0x48, 0x4c, 0x4d, 0x4e, 0x54, 0x5d, 0x5e, 0x5f, 0x60,
    0x61, 0x68, 0x69, 0x6b, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x78, 0x79, 0x7a, 0x7b, 0x7c, 0x80, 0x81,
    0x82, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0xb8, 0xb9,
    0xba, 0xbb, 0xbc, 0xc0, 0xc1, 0xc2, 0xc4, 0xc5, 0xc6,
];
pub const ATTINY85: [u16; 39] = [
    0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x2f, 0x30, 0x35, 0x36, 0x37, 0x38, 0x3c, 0x3d, 0x3e,
    0x3f, 0x41, 0x46, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f, 0x50, 0x51, 0x52, 0x53, 0x54,
    0x58, 0x59, 0x5a, 0x5b, 0x5d, 0x5e, 0x5f,
];

const fn difference(positive: u8, negative: u8, gain: u8) -> AdcInput {
    AdcInput::Differential {
        positive,
        negative,
        gain,
    }
}
const GROUND: AdcInput = AdcInput::Constant { millivolts: 0 };
const TINY_INPUTS: [AdcInput; 16] = [
    AdcInput::SingleEnded(0),
    AdcInput::SingleEnded(1),
    AdcInput::SingleEnded(2),
    AdcInput::SingleEnded(3),
    difference(2, 2, 1),
    difference(2, 2, 20),
    difference(2, 3, 1),
    difference(2, 3, 20),
    difference(0, 0, 1),
    difference(0, 0, 20),
    difference(0, 1, 1),
    difference(0, 1, 20),
    AdcInput::Constant { millivolts: 1100 },
    GROUND,
    GROUND,
    AdcInput::Temperature,
];

const TINY_ADC: AdcConfig = AdcConfig {
    admux: 0x27,
    adcsra: 0x26,
    adcsrb: 0x23,
    adcl: 0x24,
    adch: 0x25,
    interrupt: 8,
    channels: 4,
    mux_mask: 0xf,
    inputs: &TINY_INPUTS,
    references: &[
        AdcReference::Avcc,
        AdcReference::Aref,
        AdcReference::Internal1V1,
        AdcReference::Reserved,
        AdcReference::Avcc,
        AdcReference::Aref,
        AdcReference::Internal2V56,
        AdcReference::Internal2V56,
    ],
};

const fn compare(ocr: u16, interrupt: u8, bit: u8, pin: u8) -> CompareConfig {
    CompareConfig {
        ocr,
        interrupt,
        flag: bit,
        enable: bit,
        port: 0x38,
        pin,
    }
}

/// Which of the peripherals a processor gets.
struct Wanted<'a>(Option<&'a mut Random>);

impl Wanted<'_> {
    fn take(&mut self) -> bool {
        self.0.as_mut().is_none_or(|random| !random.one_in(5))
    }
}

fn add_atmega328p(avr: &mut Avr, mut wanted: Wanted<'_>) {
    if wanted.take() {
        avr.add_clock(CLOCK, HZ);
    }
    for port in [PORT_B, PORT_C, PORT_D] {
        if wanted.take() {
            avr.add_port(port);
        }
    }
    for timer in [TIMER_0, TIMER_1, TIMER_2] {
        if wanted.take() {
            avr.add_timer(timer);
        }
    }
    if wanted.take() {
        avr.add_usart(USART_0);
    }
    if wanted.take() {
        avr.add_spi(SPI);
    }
    if wanted.take() {
        avr.add_twi(TWI);
    }
    if wanted.take() {
        avr.add_adc(ADC);
    }
    if wanted.take() {
        avr.add_eeprom(EEPROM, 1024);
    }
    if wanted.take() {
        avr.add_watchdog(WATCHDOG);
    }
}

/// The parts of an `ATtiny85` that avr8js has.
fn add_attiny85(avr: &mut Avr, mut wanted: Wanted<'_>) {
    if wanted.take() {
        avr.add_clock(ClockConfig { clkpr: 0x46 }, HZ);
    }
    let port = avr.add_port(PortConfig {
        pin_change: Some(PinChangeInterrupt {
            pcie: 5,
            pcicr: 0x5b,
            pcifr: 0x5a,
            pcmsk: 0x35,
            interrupt: 2,
            mask: 0x3f,
            offset: 0,
        }),
        ..PortConfig::new(0x36)
    });
    if wanted.take() {
        avr.add_timer(TimerConfig {
            compare: [
                compare(0x49, 10, 16, 0),
                compare(0x48, 11, 8, 1),
                CompareConfig::default(),
            ],
            overflow_interrupt: 5,
            overflow_flag: 2,
            overflow_enable: 2,
            tifr: 0x58,
            timsk: 0x59,
            tcnt: 0x52,
            tccra: 0x4a,
            tccrb: 0x53,
            clock_port: 0,
            clock_pin: 0,
            ..TIMER_0
        });
        if wanted.take() {
            avr.add_tiny_timer(TINY_TIMER_1);
        }
    }
    if wanted.take() {
        avr.add_usi(port, 0, 2);
    }
    if wanted.take() {
        avr.add_adc(TINY_ADC);
    }
    if wanted.take() {
        let config = EepromConfig {
            ready_interrupt: 6,
            eecr: 0x3c,
            eedr: 0x3d,
            eearl: 0x3e,
            eearh: 0x3f,
            ..EEPROM
        };
        avr.add_eeprom(config, 512);
    }
    if wanted.take() {
        avr.add_watchdog(WatchdogConfig {
            wdtcsr: 0x41,
            ..WATCHDOG
        });
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Chip {
    Atmega328p,
    Attiny85,
}

impl Chip {
    pub fn registers(self) -> &'static [u16] {
        match self {
            Chip::Atmega328p => &ATMEGA328P,
            Chip::Attiny85 => &ATTINY85,
        }
    }

    /// The whole chip with `flash` at the start of its flash.
    pub fn whole(self, flash: &[u16]) -> Avr {
        match self {
            Chip::Atmega328p => Avr::atmega328p(flash, HZ),
            Chip::Attiny85 => {
                let mut avr = Avr::new(&[0xffff; 0x1000], 512);
                avr.cpu.write_flash(0, flash);
                add_attiny85(&mut avr, Wanted(None));
                avr
            }
        }
    }

    /// A processor of exactly this flash and RAM with a random choice of the peripherals.
    pub fn partial(self, flash: &[u16], ram: u16, random: &mut Random) -> Avr {
        let mut avr = Avr::new(flash, ram);
        match self {
            Chip::Atmega328p => add_atmega328p(&mut avr, Wanted(Some(random))),
            Chip::Attiny85 => add_attiny85(&mut avr, Wanted(Some(random))),
        }
        avr
    }
}
