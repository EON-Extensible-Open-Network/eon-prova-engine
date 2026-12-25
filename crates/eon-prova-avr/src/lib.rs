// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! 8-bit AVR microcontrollers, cycle by cycle: a port of wokwi/avr8js 0.21.1.
//!
//! It counts clock cycles and knows neither time nor nets. The state is plain data, so a chip can be
//! copied at any moment. Firmware is untrusted input: whatever the flash holds, nothing panics, loops
//! for ever or grows without a limit.

mod cpu;
mod decode;
mod execute;
mod gpio;
mod hooks;
mod interrupt;
mod output;

pub use cpu::{Cpu, Event, REGISTER_SPACE};
pub use gpio::{
    ExternalInterrupt, PinChangeInterrupt, PinOverride, PinState, Port, PortConfig, Ports, PORT_A,
    PORT_B, PORT_C, PORT_D, PORT_E, PORT_F, PORT_G, PORT_H, PORT_J, PORT_K, PORT_L,
};
pub use interrupt::{Interrupt, Sticky};
pub use output::{Output, Signal};

use hooks::Hooks;

/// A microcontroller: the processor and its peripherals.
#[derive(Clone)]
pub struct Avr {
    pub cpu: Cpu,
    pub ports: Ports,
    hooks: Hooks,
}

impl Avr {
    /// A processor without peripherals. `flash` in words, `ram` in bytes.
    pub fn new(flash: &[u16], ram: u16) -> Avr {
        Avr {
            cpu: Cpu::new(flash, ram),
            ports: Ports::default(),
            hooks: Hooks::new(),
        }
    }

    /// The number of the new port.
    pub fn add_port(&mut self, config: PortConfig) -> u8 {
        let index = self.ports.add(config);
        self.hooks.port(index, &config);
        index
    }

    /// Something outside gives a pin a level. The chip sees it when the pin is an input.
    pub fn set_pin(&mut self, port: u8, pin: u8, high: bool) {
        self.ports.set_pin(&mut self.cpu, port, pin, high);
    }

    /// What a pin does now.
    pub fn pin_state(&self, port: u8, pin: u8) -> Option<PinState> {
        Some(self.ports.get(port)?.pin_state(&self.cpu, pin))
    }

    /// Lets a compare unit take over a pin. The timers use this; it is public for tests.
    pub fn override_pin(&mut self, port_register: u16, pin: u8, mode: PinOverride) {
        self.ports
            .override_pin(&mut self.cpu, port_register, pin, mode);
    }

    /// A reset from outside. Everything scheduled is forgotten.
    pub fn reset(&mut self) {
        self.cpu.restart();
        self.cpu.clear_events();
    }

    /// What happens between two instructions: an event that is due, then an interrupt.
    pub fn tick(&mut self) {
        if let Some(event) = self.cpu.take_due_event() {
            self.fire(event);
        }
        if let Some(interrupt) = self.cpu.next_interrupt() {
            self.cpu.interrupt(interrupt.address);
            let stays = match interrupt.sticky {
                Sticky::No => false,
                Sticky::Yes => true,
                Sticky::External { port, pin } => self.ports.is_level_interrupt(port, pin),
            };
            if !stays {
                self.cpu.clear_interrupt(interrupt, true);
            }
        }
    }

    fn fire(&mut self, event: Event) {
        match event {
            Event::Host(id) => self.cpu.emit(Signal::Host(id)),
        }
    }

    /// Runs until `cycles` is reached, or an output waits to be taken.
    pub fn run(&mut self, cycles: u64) {
        while self.cpu.cycles < cycles && self.cpu.outputs().is_empty() {
            self.instruction();
            if self.cpu.cycles >= self.cpu.wake {
                self.tick();
            }
        }
    }
}
