// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

use crate::cpu::{Cpu, Event};
use crate::interrupt::Interrupt;
use crate::output::Signal;

#[derive(Clone, Copy, Debug)]
pub struct SpiConfig {
    pub interrupt: u8,
    pub spcr: u16,
    pub spsr: u16,
    pub spdr: u16,
}

/// The one of an `ATmega328P`.
pub const SPI: SpiConfig = SpiConfig {
    interrupt: 0x22,
    spcr: 0x4c,
    spsr: 0x4d,
    spdr: 0x4e,
};

const SPIE: u8 = 0x80; // SPCR, like the following ones
const SPE: u8 = 0x40;
const DORD: u8 = 0x20;
const MSTR: u8 = 0x10;
const CPOL: u8 = 0x08;
const CPHA: u8 = 0x04;
const SPR: u8 = 0x03;
const SPIF: u8 = 0x80; // SPSR: transfer complete
const WCOL: u8 = 0x40; // SPSR: write collision
const SPI2X: u8 = 0x01; // SPSR: double speed

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpiRegister {
    Control,
    Status,
    Data,
}

#[derive(Clone, Debug)]
pub struct Spi {
    config: SpiConfig,
    index: u8,
    active: bool,
    /// What the running transfer will bring in.
    incoming: u8,
}

impl Spi {
    pub(crate) fn new(config: SpiConfig, index: u8) -> Spi {
        Spi {
            config,
            index,
            active: false,
            incoming: 0,
        }
    }

    pub fn config(&self) -> &SpiConfig {
        &self.config
    }

    fn interrupt(&self) -> Interrupt {
        let SpiConfig { spsr, spcr, .. } = self.config;
        Interrupt::new(self.config.interrupt, (spsr, SPIF), (spcr, SPIE))
    }

    pub(crate) fn write(
        &mut self,
        cpu: &mut Cpu,
        (register, address): (SpiRegister, u16),
        value: u8,
    ) {
        match register {
            SpiRegister::Control => cpu.update_interrupt_enable(self.interrupt(), value),
            // The value is stored as it is, whatever this has cleared: avr8js.
            SpiRegister::Status => cpu.clear_interrupt_by_flag(self.interrupt(), value),
            SpiRegister::Data if cpu.data[usize::from(self.config.spcr)] & SPE != 0 => {
                self.transfer(cpu, value);
                return;
            }
            SpiRegister::Data => {}
        }
        cpu.data[usize::from(address)] = value;
    }

    fn transfer(&mut self, cpu: &mut Cpu, value: u8) {
        if self.active {
            cpu.set_bits(self.config.spsr, WCOL);
            return;
        }
        cpu.clear_bits(self.config.spsr, WCOL);
        cpu.clear_interrupt(self.interrupt(), true);
        self.active = true;
        self.incoming = 0;
        cpu.emit(Signal::SpiStarted {
            spi: self.index,
            value,
        });
        cpu.add_event(self.done(0), self.transfer_cycles(cpu));
    }

    fn done(&self, value: u8) -> Event {
        let spi = self.index;
        Event::SpiDone { spi, value }
    }

    /// The byte that comes in during the running transfer. Without an answer it is 0.
    pub fn answer(&mut self, cpu: &mut Cpu, value: u8) {
        if cpu.replace_event(self.done(self.incoming), self.done(value)) {
            self.incoming = value;
        }
    }

    /// The end of a transfer.
    pub(crate) fn complete(&mut self, cpu: &mut Cpu, value: u8) {
        cpu.data[usize::from(self.config.spdr)] = value;
        cpu.set_interrupt_flag(self.interrupt());
        self.active = false;
    }

    // What the registers say

    pub fn is_master(&self, cpu: &Cpu) -> bool {
        cpu.data[usize::from(self.config.spcr)] & MSTR != 0
    }

    /// The least significant bit first.
    pub fn lsb_first(&self, cpu: &Cpu) -> bool {
        cpu.data[usize::from(self.config.spcr)] & DORD != 0
    }

    /// 0 to 3. As in avr8js, CPHA counts two and CPOL one; the data sheet has it the other way round.
    pub fn mode(&self, cpu: &Cpu) -> u8 {
        let spcr = cpu.data[usize::from(self.config.spcr)];
        u8::from(spcr & CPHA != 0) * 2 + u8::from(spcr & CPOL != 0)
    }

    /// Clock cycles per bit.
    pub fn clock_divider(&self, cpu: &Cpu) -> u16 {
        let base = match cpu.data[usize::from(self.config.spcr)] & SPR {
            0 => 4,
            1 => 16,
            2 => 64,
            _ => 128,
        };
        let double = cpu.data[usize::from(self.config.spsr)] & SPI2X != 0;
        base / if double { 2 } else { 1 }
    }

    /// Clock cycles per byte.
    pub fn transfer_cycles(&self, cpu: &Cpu) -> u64 {
        u64::from(self.clock_divider(cpu)) * 8
    }
}
