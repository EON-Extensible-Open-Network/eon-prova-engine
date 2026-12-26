// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

use crate::cpu::Cpu;
use crate::output::Signal;

#[derive(Clone, Copy, Debug)]
pub struct ClockConfig {
    pub clkpr: u16,
}

/// The one of an `ATmega328P`.
pub const CLOCK: ClockConfig = ClockConfig { clkpr: 0x61 };

/// Written to CLKPR, it allows a new prescaler for four cycles.
const CLKPCE: u8 = 0x80;

/// The last seven are reserved; avr8js' authors measured them on an `ATmega328P`.
const PRESCALERS: [u16; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 256, 2, 4, 8, 16, 32, 64, 128];

/// The system clock: the oscillator and the prescaler behind it.
#[derive(Clone, Debug)]
pub struct Clock {
    /// Cycles per second of the oscillator.
    hz: u32,
    /// The last cycle in which the prescaler may be written; 0 for none.
    enabled_until: u64,
    prescaler: u16,
    /// Cycles of the oscillator until `since`, the cycle in which the prescaler last changed.
    base: u64,
    since: u64,
}

impl Clock {
    pub(crate) fn new(hz: u32) -> Clock {
        Clock {
            hz,
            enabled_until: 0,
            prescaler: 1,
            base: 0,
            since: 0,
        }
    }

    /// CLKPR.
    pub(crate) fn write(&mut self, cpu: &mut Cpu, address: u16, value: u8) {
        if self.enabled_until < cpu.cycles || self.enabled_until == 0 {
            if value == CLKPCE {
                self.enabled_until = cpu.cycles + 4;
            }
            return;
        }
        self.enabled_until = 0;
        let index = value & 0xf;
        cpu.data[usize::from(address)] = index;
        let prescaler = PRESCALERS[usize::from(index)];
        if prescaler != self.prescaler {
            self.base = self.oscillator_cycles(cpu);
            self.since = cpu.cycles;
            self.prescaler = prescaler;
            cpu.emit(Signal::ClockPrescaler(prescaler));
        }
    }

    /// Cycles per second of the oscillator, before the prescaler.
    pub fn hz(&self) -> u32 {
        self.hz
    }

    /// Cycles of the oscillator per clock cycle.
    pub fn prescaler(&self) -> u16 {
        self.prescaler
    }

    /// Cycles of the oscillator since the start. Divided by [`Clock::hz`] it is the time.
    pub fn oscillator_cycles(&self, cpu: &Cpu) -> u64 {
        let cycles = cpu.cycles.saturating_sub(self.since);
        self.base
            .saturating_add(cycles.saturating_mul(u64::from(self.prescaler)))
    }
}
