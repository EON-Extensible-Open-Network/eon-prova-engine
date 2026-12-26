// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! The universal serial interface of the `ATtiny85`.

use crate::cpu::Cpu;
use crate::gpio::Ports;
use crate::interrupt::Interrupt;

pub(crate) const USICR: u16 = 0x2d;
pub(crate) const USISR: u16 = 0x2e;
pub(crate) const USIDR: u16 = 0x2f;
const USIBR: u16 = 0x30;

const USICNT: u8 = 0x0f; // USISR: the counter
const USIDC: u8 = 1 << 4; // USISR: output collision
const USIPF: u8 = 1 << 5; // USISR: stop condition
const USIOIF: u8 = 1 << 6; // USISR: counter overflow
const USISIF: u8 = 1 << 7; // USISR: start condition

const USITC: u8 = 1 << 0; // USICR, like the following ones
const USICLK: u8 = 1 << 1;
const USIWM1: u8 = 1 << 5;
const USIOIE: u8 = 1 << 6;
const USISIE: u8 = 1 << 7;

const START: Interrupt = Interrupt::new(0x0d, (USISR, USISIF), (USICR, USISIE));
const OVERFLOW: Interrupt = Interrupt::new(0x0e, (USISR, USIOIF), (USICR, USIOIE));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsiRegister {
    Control,
    Status,
    Data,
}

/// Where it is connected.
#[derive(Clone, Copy, Debug)]
pub struct Usi {
    /// Number of its port.
    pub(crate) port: u8,
    /// Its bits in that port.
    pub(crate) data: u8,
    pub(crate) clock: u8,
}

impl Usi {
    /// Its port puts out something else: `value`.
    pub(crate) fn port_changed(self, cpu: &mut Cpu, value: u8) {
        if cpu.data[usize::from(USICR)] & USIWM1 == 0 || value & self.clock == 0 {
            return;
        }
        if value & self.data == 0 {
            cpu.set_interrupt_flag(START);
        } else {
            cpu.set_bits(USISR, USIPF);
        }
    }

    pub(crate) fn write(self, cpu: &mut Cpu, ports: &mut Ports, register: UsiRegister, value: u8) {
        match register {
            UsiRegister::Data => {
                cpu.data[usize::from(USIDR)] = value;
                self.update_output(cpu, ports);
            }
            UsiRegister::Status => {
                let flags = cpu.data[usize::from(USISR)] & (USISIF | USIOIF | USIPF);
                cpu.data[usize::from(USISR)] = flags & !value | value & USICNT;
                cpu.clear_interrupt_by_flag(START, value);
                cpu.clear_interrupt_by_flag(OVERFLOW, value);
            }
            UsiRegister::Control => self.write_control(cpu, ports, value),
        }
    }

    /// avr8js takes the mode and the clock source from the two lowest bits, which are USICLK and USITC;
    /// so in effect only `USICLK | USITC` shifts, on the falling edge.
    fn write_control(self, cpu: &mut Cpu, ports: &mut Ports, value: u8) {
        cpu.data[usize::from(USICR)] = value & !(USICLK | USITC);
        cpu.update_interrupt_enable(START, value);
        cpu.update_interrupt_enable(OVERFLOW, value);
        let input = self.pin_register(cpu, ports) & self.data != 0;
        ports.set_open_collector(self.port, if value & USICLK != 0 { self.data } else { 0 });
        if value & USITC == 0 {
            cpu.data[usize::from(USICR)] = value;
            return;
        }
        ports.write_pin(cpu, self.port, self.clock);
        if value & USICLK != 0 {
            if self.pin_register(cpu, ports) & self.clock == 0 {
                let data = &mut cpu.data[usize::from(USIDR)];
                *data = *data << 1 | u8::from(input);
                self.update_output(cpu, ports);
            }
            Usi::count(cpu);
        }
    }

    fn pin_register(self, cpu: &Cpu, ports: &Ports) -> u8 {
        let port = ports.get(self.port);
        port.map_or(0, |p| cpu.data[usize::from(p.config().pin)])
    }

    /// The highest bit goes to the data pin.
    fn update_output(self, cpu: &mut Cpu, ports: &mut Ports) {
        let Some(port) = ports.get(self.port) else {
            return;
        };
        let latch = cpu.data[usize::from(port.config().port)];
        let high = cpu.data[usize::from(USIDR)] & 0x80 != 0;
        let value = latch & !self.data | if high { self.data } else { 0 };
        ports.write_port(cpu, self.port, value);
        // It should be high (pulled up), but something holds it low.
        if value & 0x80 != 0 && self.pin_register(cpu, ports) & 0x80 == 0 {
            cpu.set_bits(USISR, USIDC);
        } else {
            cpu.clear_bits(USISR, USIDC);
        }
    }

    fn count(cpu: &mut Cpu) {
        let status = cpu.data[usize::from(USISR)];
        let counter = status.wrapping_add(1) & USICNT;
        cpu.data[usize::from(USISR)] = status & !USICNT | counter;
        if counter == 0 {
            cpu.data[usize::from(USIBR)] = cpu.data[usize::from(USIDR)];
            cpu.set_interrupt_flag(OVERFLOW);
        }
    }
}
