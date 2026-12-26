// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

use crate::clock::Clock;
use crate::cpu::{Cpu, Event};
use crate::interrupt::Interrupt;
use crate::output::Signal;

#[derive(Clone, Copy, Debug)]
pub struct WatchdogConfig {
    pub interrupt: u8,
    pub mcusr: u16,
    pub wdtcsr: u16,
}

/// The one of an `ATmega328P`.
pub const WATCHDOG: WatchdogConfig = WatchdogConfig {
    interrupt: 0x0c,
    mcusr: 0x54,
    wdtcsr: 0x60,
};

const WDRF: u8 = 0x08; // MCUSR: the last reset came from the watchdog
const WDIF: u8 = 0x80; // WDTCSR, like the following ones
const WDIE: u8 = 0x40;
const WDP3: u8 = 0x20;
const WDCE: u8 = 0x10; // allows changes for four cycles
const WDE: u8 = 0x08;
const WDP210: u8 = 0x07;
const PROTECTED: u8 = WDE | WDP3 | WDP210;

/// Cycles per second of its own oscillator.
const OSCILLATOR: u64 = 128_000;

#[derive(Clone, Debug)]
pub struct Watchdog {
    config: WatchdogConfig,
    /// The first cycle in which the protected bits can no longer be changed.
    change_enabled: u64,
    timeout: u64,
    enabled: bool,
    scheduled: bool,
}

impl Watchdog {
    pub(crate) fn new(config: WatchdogConfig) -> Watchdog {
        Watchdog {
            config,
            change_enabled: 0,
            timeout: 0,
            enabled: false,
            scheduled: false,
        }
    }

    pub fn config(&self) -> &WatchdogConfig {
        &self.config
    }

    fn interrupt(&self) -> Interrupt {
        let register = self.config.wdtcsr;
        Interrupt::new(self.config.interrupt, (register, WDIF), (register, WDIE))
    }

    /// WDTCSR.
    pub(crate) fn write(&mut self, cpu: &mut Cpu, clock: &Clock, mut value: u8) {
        let register = usize::from(self.config.wdtcsr);
        if value & WDCE != 0 && value & WDE != 0 {
            self.change_enabled = cpu.cycles + 4;
            value &= !PROTECTED;
        } else {
            if cpu.cycles >= self.change_enabled {
                value = value & !PROTECTED | cpu.data[register] & PROTECTED;
            }
            self.enabled = value & (WDE | WDIE) != 0;
            cpu.data[register] = value;
        }
        if self.enabled {
            self.restart(cpu, clock);
            if !self.scheduled {
                self.schedule(cpu);
            }
        }
        cpu.clear_interrupt_by_flag(self.interrupt(), value);
    }

    /// The WDR instruction: it starts to count from zero.
    pub(crate) fn restart(&mut self, cpu: &Cpu, clock: &Clock) {
        let cycles = u64::from(clock.hz()) * u64::from(self.prescaler(cpu))
            / (u64::from(clock.prescaler()) * OSCILLATOR);
        self.timeout = cpu.cycles + cycles;
    }

    fn schedule(&self, cpu: &mut Cpu) {
        cpu.add_event(Event::Watchdog, self.timeout.saturating_sub(cpu.cycles));
    }

    /// Looks whether the time is over.
    pub(crate) fn check(&mut self, cpu: &mut Cpu, clock: &Clock) {
        if self.enabled && cpu.cycles >= self.timeout {
            let register = usize::from(self.config.wdtcsr);
            let mode = cpu.data[register] & (WDIE | WDE);
            if mode & WDIE != 0 {
                cpu.set_interrupt_flag(self.interrupt());
            }
            if mode == WDIE | WDE {
                cpu.data[register] &= !WDIE;
            } else if mode == WDE {
                cpu.emit(Signal::WatchdogReset);
                cpu.restart();
                self.scheduled = false;
                cpu.data[usize::from(self.config.mcusr)] |= WDRF;
                return;
            }
            self.restart(cpu, clock);
        }
        self.scheduled = self.enabled;
        if self.enabled {
            self.schedule(cpu);
        }
    }

    /// The cycle in which its time is over, if it is enabled.
    pub fn timeout(&self) -> u64 {
        self.timeout
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Steps of its oscillator until the time is over; 2048 are 16 ms.
    pub fn prescaler(&self, cpu: &Cpu) -> u32 {
        let register = cpu.data[usize::from(self.config.wdtcsr)];
        2048 << ((register & WDP3) >> 2 | register & WDP210)
    }
}
