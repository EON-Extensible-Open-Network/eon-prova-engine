// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

use crate::adc::AdcInput;
use crate::twi::TwiAction;

/// Something the world outside the chip has to know. avr8js calls a function of its host at these
/// moments; here the host reads a list, so a chip is plain data that can be copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// The cycle in which it happened.
    pub at: u64,
    pub signal: Signal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// An [`crate::Event::Host`] is due.
    Host(u32),
    /// A byte written to UDR has gone into the shift register: it leaves now, bit by bit.
    SerialSent { usart: u8, value: u8 },
    /// A byte that came in is complete.
    SerialReceived { usart: u8, value: u8 },
    /// The baud rate or the format may have changed.
    SerialConfig { usart: u8 },
    /// A byte leaves. The one that comes in is given with [`crate::Spi::answer`] while it does.
    SpiStarted { spi: u8, value: u8 },
    /// The two-wire bus. Only a host that has set [`crate::Twi::attached`] answers.
    Twi { twi: u8, action: TwiAction },
    /// A conversion begins. [`crate::Adc::answer`] can set its result until it is done.
    AdcStarted(AdcInput),
    /// ADATE and ADTS want this event to start conversions. Only the free running mode does.
    AdcTrigger(u8),
    /// The clock is divided by another number.
    ClockPrescaler(u16),
    /// The first word executed that is no instruction of the chip, at this byte address of the flash.
    /// Only once for a chip, also after [`crate::Avr::reset`] and a reset by the watchdog.
    BadOpcode { address: u32, word: u16 },
    /// The watchdog resets the chip.
    WatchdogReset,
    /// A port drives something else: another level, or another direction. Bits of inputs are the PORT
    /// bits, which switch the pull-up resistors.
    Port {
        port: u8,
        value: u8,
        old: u8,
        ddr: u8,
    },
}
