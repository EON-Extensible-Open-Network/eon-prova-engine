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
mod timer;

pub use cpu::{Cpu, Event, REGISTER_SPACE};
pub use gpio::{
    ExternalInterrupt, PinChangeInterrupt, PinOverride, PinState, Port, PortConfig, Ports, PORT_A,
    PORT_B, PORT_C, PORT_D, PORT_E, PORT_F, PORT_G, PORT_H, PORT_J, PORT_K, PORT_L,
};
pub use interrupt::{Interrupt, Sticky};
pub use output::{Output, Signal};
pub use timer::{CompareConfig, Timer, TimerConfig, TIMER_0, TIMER_1, TIMER_2};

use gpio::MAX_CLOCK_EDGES;
use hooks::Hooks;

/// A microcontroller: the processor and its peripherals.
#[derive(Clone)]
pub struct Avr {
    pub cpu: Cpu,
    pub ports: Ports,
    pub timers: Vec<Timer>,
    hooks: Hooks,
}

impl Avr {
    /// A processor without peripherals. `flash` in words, `ram` in bytes.
    pub fn new(flash: &[u16], ram: u16) -> Avr {
        Avr {
            cpu: Cpu::new(flash, ram),
            ports: Ports::default(),
            timers: Vec::new(),
            hooks: Hooks::new(),
        }
    }

    /// The number of the new port.
    pub fn add_port(&mut self, config: PortConfig) -> u8 {
        let index = self.ports.add(config);
        self.hooks.port(index, &config);
        index
    }

    /// The number of the new timer.
    pub fn add_timer(&mut self, config: TimerConfig) -> u8 {
        let index = self.timers.len() as u8;
        let timer = Timer::new(config, index, &mut self.cpu, &mut self.ports);
        self.timers.push(timer);
        self.hooks.timer(index, &config);
        index
    }

    /// Something outside gives a pin a level. The chip sees it when the pin is an input.
    pub fn set_pin(&mut self, port: u8, pin: u8, high: bool) {
        self.ports.set_pin(&mut self.cpu, port, pin, high);
        self.count_clock_edges();
    }

    /// What a pin does now.
    pub fn pin_state(&self, port: u8, pin: u8) -> Option<PinState> {
        Some(self.ports.get(port)?.pin_state(&self.cpu, pin))
    }

    /// Lets a compare unit take over a pin. The timers use this; it is public for tests.
    pub fn override_pin(&mut self, port_register: u16, pin: u8, mode: PinOverride) {
        self.ports
            .override_pin(&mut self.cpu, port_register, pin, mode);
        self.count_clock_edges();
    }

    /// A reset from outside. Everything scheduled is forgotten.
    pub fn reset(&mut self) {
        self.cpu.restart();
        self.cpu.clear_events();
    }

    /// What happens between two instructions: an event that is due, then an interrupt.
    pub fn tick(&mut self) {
        self.count_clock_edges();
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
            Event::Timer(i) => {
                if let Some(timer) = self.timers.get_mut(usize::from(i)) {
                    timer.step(&mut self.cpu, &mut self.ports);
                }
            }
        }
        self.count_clock_edges();
    }

    /// Lets the timers count the edges on their clock pins, one after the other. A timer that counts can
    /// change a pin and so cause the next edge; if they ever did that in a circle, the rest would have to
    /// wait for the next instruction.
    #[inline]
    fn count_clock_edges(&mut self) {
        if self.ports.has_clock_edges() {
            self.count_waiting_clock_edges();
        }
    }

    fn count_waiting_clock_edges(&mut self) {
        for _ in 0..MAX_CLOCK_EDGES {
            let Some(edge) = self.ports.take_clock_edge() else {
                return;
            };
            if let Some(timer) = self.timers.get_mut(usize::from(edge.timer)) {
                timer.clock_edge(&mut self.cpu, &mut self.ports, edge.rising);
            }
        }
        self.cpu.look_up();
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
