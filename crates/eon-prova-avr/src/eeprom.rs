// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

use crate::cpu::{Cpu, Event};
use crate::interrupt::{Interrupt, Sticky};

#[derive(Clone, Copy, Debug)]
pub struct EepromConfig {
    pub ready_interrupt: u8,
    pub eecr: u16,
    pub eedr: u16,
    pub eearl: u16,
    pub eearh: u16,
    /// Clock cycles that erasing a byte takes.
    pub erase_cycles: u32,
    /// Clock cycles that writing a byte takes.
    pub write_cycles: u32,
}

/// The one of an `ATmega328P`.
pub const EEPROM: EepromConfig = EepromConfig {
    ready_interrupt: 0x2c,
    eecr: 0x3f,
    eedr: 0x40,
    eearl: 0x41,
    eearh: 0x42,
    erase_cycles: 28_800, // 1.8 ms at 16 MHz
    write_cycles: 28_800,
};

// EECR
const EERE: u8 = 1 << 0; // read
const EEPE: u8 = 1 << 1; // write
const EEMPE: u8 = 1 << 2; // allows EEPE for four cycles
const EERIE: u8 = 1 << 3;
const EEPM0: u8 = 1 << 4; // erase only
const EEPM1: u8 = 1 << 5; // write only
const WRITABLE: u8 = EEPE | EEMPE | EERIE | EEPM0 | EEPM1;

const ARMED_CYCLES: u64 = 4;

#[derive(Clone, Debug)]
pub struct Eeprom {
    config: EepromConfig,
    /// The bytes it holds. An address behind the end reads 0.
    pub memory: Vec<u8>,
    /// The first cycle in which EEPE no longer has an effect.
    armed_until: u64,
    /// The cycle in which the last write is over.
    busy_until: u64,
}

impl Eeprom {
    /// An erased one of `size` bytes.
    pub(crate) fn new(config: EepromConfig, size: usize) -> Eeprom {
        Eeprom {
            config,
            memory: vec![0xff; size],
            armed_until: 0,
            busy_until: 0,
        }
    }

    pub fn config(&self) -> &EepromConfig {
        &self.config
    }

    /// Asked for while EEPE is clear.
    fn interrupt(&self) -> Interrupt {
        let register = self.config.eecr;
        let mut interrupt = Interrupt::new(
            self.config.ready_interrupt,
            (register, EEPE),
            (register, EERIE),
        );
        interrupt.inverse_flag = true;
        interrupt.sticky(Sticky::Yes)
    }

    /// EECR.
    pub(crate) fn write(&mut self, cpu: &mut Cpu, value: u8) {
        let EepromConfig {
            eecr,
            eedr,
            eearl,
            eearh,
            ..
        } = self.config;
        let address = usize::from(u16::from_be_bytes([
            cpu.data[usize::from(eearh)],
            cpu.data[usize::from(eearl)],
        ]));
        let kept = cpu.data[usize::from(eecr)] & !WRITABLE;
        cpu.data[usize::from(eecr)] = kept | value & WRITABLE;
        cpu.update_interrupt_enable(self.interrupt(), value);
        if value & EERE != 0 {
            cpu.clear_interrupt(self.interrupt(), true);
        }
        if value & EEMPE != 0 {
            self.armed_until = cpu.cycles + ARMED_CYCLES;
            cpu.add_event(Event::EepromDisarm, ARMED_CYCLES);
        }
        if value & EERE != 0 {
            cpu.data[usize::from(eedr)] = self.memory.get(address).copied().unwrap_or(0);
            cpu.cycles += 4; // the processor waits
            return;
        }
        if value & EEPE == 0 {
            return;
        }
        if cpu.cycles >= self.armed_until {
            cpu.clear_bits(eecr, EEPE);
            return;
        }
        if cpu.cycles < self.busy_until {
            return;
        }
        let mut cycles = 0;
        let mut cell = self.memory.get_mut(address);
        if value & EEPM1 == 0 {
            if let Some(byte) = cell.as_deref_mut() {
                *byte = 0xff;
            }
            cycles += u64::from(self.config.erase_cycles);
        }
        if value & EEPM0 == 0 {
            if let Some(byte) = cell {
                *byte &= cpu.data[usize::from(eedr)];
            }
            cycles += u64::from(self.config.write_cycles);
        }
        self.busy_until = cpu.cycles + cycles;
        cpu.set_bits(eecr, EEPE);
        cpu.add_event(Event::EepromReady, cycles);
        cpu.cycles += 2; // the processor waits
    }

    pub(crate) fn disarm(&mut self, cpu: &mut Cpu) {
        cpu.clear_bits(self.config.eecr, EEMPE);
    }

    pub(crate) fn ready(&mut self, cpu: &mut Cpu) {
        cpu.set_interrupt_flag(self.interrupt());
    }
}
