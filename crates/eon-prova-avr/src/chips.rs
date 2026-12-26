// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

use crate::{
    Avr, ADC, CLOCK, EEPROM, PORT_B, PORT_C, PORT_D, SPI, TIMER_0, TIMER_1, TIMER_2, TWI, USART_0,
    WATCHDOG,
};

impl Avr {
    /// An `ATmega328P` with everything it has. `flash` in words, `hz` of its oscillator. The ports B, C
    /// and D have the numbers 0, 1 and 2.
    pub fn atmega328p(flash: &[u16], hz: u32) -> Avr {
        const FLASH_WORDS: usize = 0x4000;
        let mut avr = Avr::new(&vec![0xffff; FLASH_WORDS], 2048);
        avr.cpu.write_flash(0, flash);
        avr.add_clock(CLOCK, hz);
        for port in [PORT_B, PORT_C, PORT_D] {
            avr.add_port(port);
        }
        for timer in [TIMER_0, TIMER_1, TIMER_2] {
            avr.add_timer(timer);
        }
        avr.add_usart(USART_0);
        avr.add_spi(SPI);
        avr.add_twi(TWI);
        avr.add_adc(ADC);
        avr.add_eeprom(EEPROM, 1024);
        avr.add_watchdog(WATCHDOG);
        avr
    }
}
