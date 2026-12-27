// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! What reading and writing registers sets off. avr8js keeps a closure per address; this is a table with
//! an enum per address. As there, the last peripheral that asks for an address gets it.

use crate::adc::AdcConfig;
use crate::eeprom::EepromConfig;
use crate::gpio::PortConfig;
use crate::spi::{SpiConfig, SpiRegister};
use crate::timer::{TimerConfig, TimerRegister};
use crate::tiny_timer::{SharedHooks, TinyTimerConfig, TinyTimerRegister};
use crate::twi::TwiConfig;
use crate::usart::{UsartConfig, UsartRegister};
use crate::usi::{UsiRegister, USICR, USIDR, USISR};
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
    TinyTimer(TinyTimerRegister),
    Usart(u8, UsartRegister),
    Spi(u8, SpiRegister),
    Twi(u8),
    Usi(UsiRegister),
    Adc,
    AdcB,
    Eeprom,
    Clock,
    Watchdog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadHook {
    None,
    TimerCounter(u8),
    TinyTimerCounter,
    UsartData(u8),
    AdcData,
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
    pub fn clock(&mut self, clkpr: u16) {
        self.on_write(clkpr, WriteHook::Clock);
    }

    pub fn watchdog(&mut self, wdtcsr: u16) {
        self.on_write(wdtcsr, WriteHook::Watchdog);
    }

    fn on_write(&mut self, address: u16, hook: WriteHook) {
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

    /// Returns what the registers it shares with another timer did before.
    pub fn tiny_timer(&mut self, config: &TinyTimerConfig) -> SharedHooks {
        self.on_read(config.tcnt1, ReadHook::TinyTimerCounter);
        let mut replace = |address, register| {
            let slot = self.write.get(usize::from(address)).copied();
            self.on_write(address, WriteHook::TinyTimer(register));
            // A second timer of this kind replaces the first one.
            slot.filter(|hook| !matches!(hook, WriteHook::TinyTimer(_)))
                .unwrap_or(WriteHook::None)
        };
        replace(config.tccr1, TinyTimerRegister::Control);
        replace(config.tcnt1, TinyTimerRegister::Counter);
        replace(config.ocr1a, TinyTimerRegister::CompareA);
        replace(config.ocr1b, TinyTimerRegister::CompareB);
        replace(config.ocr1c, TinyTimerRegister::CompareC);
        SharedHooks {
            general: replace(config.gtccr, TinyTimerRegister::General),
            flags: replace(config.tifr, TinyTimerRegister::Flags),
            mask: replace(config.timsk, TinyTimerRegister::Mask),
        }
    }

    pub fn usart(&mut self, index: u8, config: &UsartConfig) {
        self.on_read(config.udr, ReadHook::UsartData(index));
        for (address, register) in [
            (config.ucsra, UsartRegister::ControlA),
            (config.ucsrb, UsartRegister::ControlB),
            (config.ucsrc, UsartRegister::ControlC),
            (config.udr, UsartRegister::Data),
            (config.ubrrh, UsartRegister::Baud),
            (config.ubrrl, UsartRegister::Baud),
        ] {
            self.on_write(address, WriteHook::Usart(index, register));
        }
    }

    pub fn spi(&mut self, index: u8, config: SpiConfig) {
        self.on_write(config.spdr, WriteHook::Spi(index, SpiRegister::Data));
        self.on_write(config.spcr, WriteHook::Spi(index, SpiRegister::Control));
        self.on_write(config.spsr, WriteHook::Spi(index, SpiRegister::Status));
    }

    pub fn twi(&mut self, index: u8, config: &TwiConfig) {
        self.on_write(config.twcr, WriteHook::Twi(index));
    }

    pub fn usi(&mut self) {
        self.on_write(USIDR, WriteHook::Usi(UsiRegister::Data));
        self.on_write(USISR, WriteHook::Usi(UsiRegister::Status));
        self.on_write(USICR, WriteHook::Usi(UsiRegister::Control));
    }

    pub fn adc(&mut self, config: &AdcConfig) {
        self.on_write(config.adcsra, WriteHook::Adc);
        self.on_write(config.adcsrb, WriteHook::AdcB);
        self.on_read(config.adcl, ReadHook::AdcData);
        self.on_read(config.adch, ReadHook::AdcData);
    }

    pub fn eeprom(&mut self, config: &EepromConfig) {
        self.on_write(config.eecr, WriteHook::Eeprom);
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
        let Avr { cpu, ports, .. } = self;
        let value = match hook {
            ReadHook::TimerCounter(i) => match self.timers.get_mut(usize::from(i)) {
                Some(timer) => timer.read_tcnt(cpu, ports),
                None => 0,
            },
            ReadHook::TinyTimerCounter => match &mut self.tiny_timer {
                Some(timer) => timer.read_tcnt(cpu, ports),
                None => 0,
            },
            ReadHook::UsartData(i) => match self.usarts.get_mut(usize::from(i)) {
                Some(usart) => usart.read_data(cpu),
                None => 0,
            },
            ReadHook::AdcData => match &mut self.adc {
                Some(adc) => adc.read(cpu, address),
                None => 0,
            },
            ReadHook::None => cpu.data[usize::from(address)],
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
            None | Some(WriteHook::None) => self.cpu.store_unhooked(address, value),
            Some(hook) => {
                self.write_hook(hook, address, value, mask);
                self.count_clock_edges();
            }
        }
    }

    fn write_hook(&mut self, hook: WriteHook, address: u16, value: u8, mask: u8) {
        let Avr { cpu, ports, .. } = self;
        match hook {
            WriteHook::None => cpu.store_unhooked(address, value),
            WriteHook::PortDdr(port) => ports.write_ddr(cpu, port, value),
            WriteHook::PortPort(port) => ports.write_port(cpu, port, value),
            WriteHook::PortPin(port) => ports.write_pin(cpu, port, value & mask),
            WriteHook::InterruptControl => ports.write_interrupt_control(cpu, address, value),
            WriteHook::InterruptMask => ports.write_interrupt_mask(cpu, address, value),
            WriteHook::InterruptFlags => ports.write_interrupt_flags(cpu, value),
            WriteHook::PinChangeFlags => ports.write_pin_change_flags(cpu, value),
            WriteHook::PinChangeMask => ports.write_pin_change_mask(cpu, address, value),
            WriteHook::Timer(i, register) => {
                if let Some(timer) = self.timers.get_mut(usize::from(i)) {
                    timer.write(cpu, ports, (register, address), value);
                }
            }
            WriteHook::TinyTimer(register) => {
                self.write_tiny_timer(register, address, value, mask);
            }
            WriteHook::Usart(i, register) => {
                if let Some(usart) = self.usarts.get_mut(usize::from(i)) {
                    usart.write(cpu, (register, address), value);
                }
            }
            WriteHook::Spi(i, register) => {
                if let Some(spi) = self.spis.get_mut(usize::from(i)) {
                    spi.write(cpu, (register, address), value);
                }
            }
            WriteHook::Twi(i) => {
                if let Some(twi) = self.twis.get_mut(usize::from(i)) {
                    twi.write(cpu, value);
                }
            }
            WriteHook::Usi(register) => {
                if let Some(usi) = self.usi {
                    usi.write(cpu, ports, register, value);
                }
            }
            WriteHook::Adc => {
                if let Some(adc) = &mut self.adc {
                    adc.write(cpu, value);
                }
            }
            WriteHook::AdcB => {
                if let Some(adc) = &mut self.adc {
                    adc.write_b(cpu, value);
                }
            }
            WriteHook::Eeprom => {
                if let Some(eeprom) = &mut self.eeprom {
                    eeprom.write(cpu, value);
                }
            }
            WriteHook::Clock => self.clock.write(cpu, address, value),
            WriteHook::Watchdog => {
                if let Some(watchdog) = &mut self.watchdog {
                    watchdog.write(cpu, &self.clock, value);
                }
            }
        }
    }

    /// Three registers belong to timer 0 as well; what it does with them comes in between.
    fn write_tiny_timer(&mut self, register: TinyTimerRegister, address: u16, value: u8, mask: u8) {
        let Some(mut timer) = self.tiny_timer.take() else {
            return;
        };
        let shared = timer.shared;
        match register {
            TinyTimerRegister::General => {
                let value = timer.strobe(&mut self.cpu, &mut self.ports, value);
                self.write_hook(shared.general, address, value, mask);
                timer.update_pins(&mut self.cpu, &mut self.ports);
            }
            TinyTimerRegister::Flags => {
                self.write_hook(shared.flags, address, value, mask);
                timer.clear_flags(&mut self.cpu, value);
            }
            TinyTimerRegister::Mask => {
                self.write_hook(shared.mask, address, value, mask);
                timer.enable_interrupts(&mut self.cpu, value);
                self.cpu.store(address, value);
            }
            _ => timer.write(&mut self.cpu, &mut self.ports, (register, address), value),
        }
        self.tiny_timer = Some(timer);
    }
}
