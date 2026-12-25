// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! What reading and writing registers sets off. avr8js keeps a closure per address; this is a table with
//! an enum per address. As there, the last peripheral that asks for an address gets it.

use crate::gpio::PortConfig;
use crate::timer::{TimerConfig, TimerRegister};
use crate::Avr;

/// I/O registers are below this address on every chip.
pub(crate) const HOOKED: usize = 0x200;

/// The number is that of the port, timer and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteHook {
    None,
    PortDdr(u8),
    PortPort(u8),
    PortPin(u8),
    InterruptControl,
    InterruptMask,
    InterruptFlags,
    PinChangeFlags,
    PinChangeMask,
    Timer(u8, TimerRegister),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadHook {
    None,
    TimerCounter(u8),
}

#[derive(Clone)]
pub(crate) struct Hooks {
    write: Box<[WriteHook; HOOKED]>,
    read: Box<[ReadHook; HOOKED]>,
}

impl Hooks {
    pub fn new() -> Hooks {
        Hooks {
            write: Box::new([WriteHook::None; HOOKED]),
            read: Box::new([ReadHook::None; HOOKED]),
        }
    }

    /// Address 0 stands for a register the chip does not have.
    pub fn on_write(&mut self, address: u16, hook: WriteHook) {
        if address != 0 {
            if let Some(slot) = self.write.get_mut(usize::from(address)) {
                *slot = hook;
            }
        }
    }

    fn on_read(&mut self, address: u16, hook: ReadHook) {
        if let Some(slot) = self.read.get_mut(usize::from(address)) {
            *slot = hook;
        }
    }

    pub fn port(&mut self, index: u8, config: &PortConfig) {
        self.on_write(config.ddr, WriteHook::PortDdr(index));
        self.on_write(config.port, WriteHook::PortPort(index));
        self.on_write(config.pin, WriteHook::PortPin(index));
        for external in config.external_interrupts.into_iter().flatten() {
            self.on_write(external.eicr, WriteHook::InterruptControl);
            self.on_write(external.eimsk, WriteHook::InterruptMask);
            self.on_write(external.eifr, WriteHook::InterruptFlags);
        }
        if let Some(pin_change) = config.pin_change {
            self.on_write(pin_change.pcifr, WriteHook::PinChangeFlags);
            self.on_write(pin_change.pcmsk, WriteHook::PinChangeMask);
        }
    }

    pub fn timer(&mut self, index: u8, config: &TimerConfig) {
        self.on_read(config.tcnt, ReadHook::TimerCounter(index));
        let mut on_write = |address, register| {
            self.on_write(address, WriteHook::Timer(index, register));
        };
        on_write(config.tcnt, TimerRegister::Counter);
        for (unit, compare) in config.compare.iter().enumerate() {
            on_write(compare.ocr, TimerRegister::Compare(unit as u8));
            if config.wide && compare.ocr != 0 {
                on_write(compare.ocr + 1, TimerRegister::CompareHigh);
            }
        }
        if config.wide {
            on_write(config.icr, TimerRegister::Capture);
            on_write(config.tcnt + 1, TimerRegister::High);
            on_write(config.icr + 1, TimerRegister::High);
        }
        on_write(config.tccra, TimerRegister::ControlA);
        on_write(config.tccrb, TimerRegister::ControlB);
        on_write(config.tccrc, TimerRegister::ControlC);
        on_write(config.tifr, TimerRegister::Flags);
        on_write(config.timsk, TimerRegister::Mask);
    }
}

impl Avr {
    /// Reads as an instruction does, with everything that reading a register sets off.
    #[inline]
    pub fn read_data(&mut self, address: u16) -> u8 {
        match self.hooks.read.get(usize::from(address)).copied() {
            None | Some(ReadHook::None) => self.cpu.data[usize::from(address)],
            Some(hook) => self.read_hook(hook, address),
        }
    }

    fn read_hook(&mut self, hook: ReadHook, address: u16) -> u8 {
        let Avr {
            cpu, ports, timers, ..
        } = self;
        let value = match hook {
            ReadHook::None => cpu.data[usize::from(address)],
            ReadHook::TimerCounter(i) => timers[usize::from(i)].read_tcnt(cpu, ports),
        };
        self.count_clock_edges();
        value
    }

    /// Writes as an instruction does, with everything that writing a register sets off.
    #[inline]
    pub fn write_data(&mut self, address: u16, value: u8) {
        self.write_data_masked(address, value, 0xff);
    }

    /// SBI and CBI say which bit they mean: `mask`.
    #[inline]
    pub fn write_data_masked(&mut self, address: u16, value: u8, mask: u8) {
        match self.hooks.write.get(usize::from(address)).copied() {
            None | Some(WriteHook::None) => self.cpu.store(address, value),
            Some(hook) => {
                self.write_hook(hook, address, value, mask);
                self.count_clock_edges();
            }
        }
    }

    fn write_hook(&mut self, hook: WriteHook, address: u16, value: u8, mask: u8) {
        let Avr {
            cpu, ports, timers, ..
        } = self;
        match hook {
            WriteHook::None => cpu.store(address, value),
            WriteHook::PortDdr(port) => ports.write_ddr(cpu, port, value),
            WriteHook::PortPort(port) => ports.write_port(cpu, port, value),
            WriteHook::PortPin(port) => ports.write_pin(cpu, port, value & mask),
            WriteHook::InterruptControl => ports.write_interrupt_control(cpu, address, value),
            WriteHook::InterruptMask => ports.write_interrupt_mask(cpu, address, value),
            WriteHook::InterruptFlags => ports.write_interrupt_flags(cpu, value),
            WriteHook::PinChangeFlags => ports.write_pin_change_flags(cpu, value),
            WriteHook::PinChangeMask => ports.write_pin_change_mask(cpu, address, value),
            WriteHook::Timer(timer, register) => {
                timers[usize::from(timer)].write(cpu, ports, (register, address), value);
            }
        }
    }
}
