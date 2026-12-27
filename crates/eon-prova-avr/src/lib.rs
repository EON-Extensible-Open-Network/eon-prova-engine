// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! 8-bit AVR microcontrollers, cycle by cycle: a port of wokwi/avr8js 0.21.1.
//!
//! It counts clock cycles and knows neither time nor nets. The state is plain data, so a chip can be
//! copied at any moment. Firmware is untrusted input: whatever the flash holds, nothing panics, loops
//! for ever or grows without a limit.

mod adc;
mod chips;
mod clock;
mod cpu;
mod decode;
mod eeprom;
mod execute;
mod gpio;
mod hooks;
mod interrupt;
mod output;
mod spi;
mod timer;
mod tiny_timer;
mod twi;
mod usart;
mod usi;
mod watchdog;

pub use adc::{Adc, AdcConfig, AdcInput, AdcReference, ADC};
pub use clock::{Clock, ClockConfig, CLOCK};
pub use cpu::{Cpu, Event, REGISTER_SPACE};
pub use eeprom::{Eeprom, EepromConfig, EEPROM};
pub use gpio::{
    ExternalInterrupt, PinChangeInterrupt, PinOverride, PinState, Port, PortConfig, Ports, PORT_A,
    PORT_B, PORT_C, PORT_D, PORT_E, PORT_F, PORT_G, PORT_H, PORT_J, PORT_K, PORT_L,
};
pub use interrupt::{Interrupt, Sticky};
pub use output::{Output, Signal};
pub use spi::{Spi, SpiConfig, SPI};
pub use timer::{CompareConfig, Timer, TimerConfig, TIMER_0, TIMER_1, TIMER_2};
pub use tiny_timer::{TinyTimer, TinyTimerConfig, TINY_TIMER_1};
pub use twi::{Twi, TwiAction, TwiConfig, TWI};
pub use usart::{Arrived, Usart, UsartConfig, USART_0};
pub use usi::Usi;
pub use watchdog::{Watchdog, WatchdogConfig, WATCHDOG};

use gpio::MAX_CLOCK_EDGES;
use hooks::Hooks;

/// A microcontroller: the processor and its peripherals.
#[derive(Clone)]
pub struct Avr {
    pub cpu: Cpu,
    pub ports: Ports,
    pub timers: Vec<Timer>,
    pub tiny_timer: Option<TinyTimer>,
    pub usarts: Vec<Usart>,
    pub spis: Vec<Spi>,
    pub twis: Vec<Twi>,
    pub usi: Option<Usi>,
    pub adc: Option<Adc>,
    pub eeprom: Option<Eeprom>,
    pub clock: Clock,
    pub watchdog: Option<Watchdog>,
    hooks: Hooks,
    /// [`Avr::fire_events`] has stopped at a question and has to go on after the answer.
    question: bool,
}

/// The frequency of a chip whose clock nobody has set.
const DEFAULT_HZ: u32 = 16_000_000;

impl Avr {
    /// A processor without peripherals. `flash` in words, `ram` in bytes.
    pub fn new(flash: &[u16], ram: u16) -> Avr {
        Avr {
            cpu: Cpu::new(flash, ram),
            ports: Ports::default(),
            timers: Vec::new(),
            tiny_timer: None,
            usarts: Vec::new(),
            spis: Vec::new(),
            twis: Vec::new(),
            usi: None,
            adc: None,
            eeprom: None,
            clock: Clock::new(DEFAULT_HZ),
            watchdog: None,
            hooks: Hooks::new(),
            question: false,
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

    /// The timer 1 of an `ATtiny85`, after the timer it shares registers with.
    pub fn add_tiny_timer(&mut self, config: TinyTimerConfig) {
        let shared = self.hooks.tiny_timer(&config);
        self.tiny_timer = Some(TinyTimer::new(config, shared));
    }

    /// The number of the new serial port.
    pub fn add_usart(&mut self, config: UsartConfig) -> u8 {
        let index = self.usarts.len() as u8;
        self.usarts.push(Usart::new(config, index, &mut self.cpu));
        self.hooks.usart(index, &config);
        index
    }

    /// The number of the new SPI.
    pub fn add_spi(&mut self, config: SpiConfig) -> u8 {
        let index = self.spis.len() as u8;
        self.spis.push(Spi::new(config, index));
        self.hooks.spi(index, config);
        index
    }

    /// The number of the new two-wire interface.
    pub fn add_twi(&mut self, config: TwiConfig) -> u8 {
        let index = self.twis.len() as u8;
        self.twis.push(Twi::new(config, index, &mut self.cpu));
        self.hooks.twi(index, &config);
        index
    }

    /// The universal serial interface, on two pins of a port.
    pub fn add_usi(&mut self, port: u8, data_pin: u8, clock_pin: u8) {
        let usi = Usi {
            port,
            data: 1 << (data_pin & 7),
            clock: 1 << (clock_pin & 7),
        };
        self.usi = Some(usi);
        self.ports.connect_usi(usi);
        self.hooks.usi();
    }

    pub fn add_adc(&mut self, config: AdcConfig) {
        self.adc = Some(Adc::new(config));
        self.hooks.adc(&config);
    }

    /// An erased EEPROM of `size` bytes.
    pub fn add_eeprom(&mut self, config: EepromConfig, size: usize) {
        self.eeprom = Some(Eeprom::new(config, size));
        self.hooks.eeprom(&config);
    }

    /// The register that divides the clock, and the frequency of the oscillator.
    pub fn add_clock(&mut self, config: ClockConfig, hz: u32) {
        self.clock = Clock::new(hz);
        self.hooks.clock(config.clkpr);
    }

    pub fn add_watchdog(&mut self, config: WatchdogConfig) {
        self.watchdog = Some(Watchdog::new(config));
        self.hooks.watchdog(config.wdtcsr);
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

    /// A byte begins to arrive at a serial port. False when it cannot take one now.
    pub fn receive(&mut self, usart: u8, value: u8) -> bool {
        let usart = self.usarts.get_mut(usize::from(usart));
        usart.is_some_and(|usart| usart.receive(&mut self.cpu, value))
    }

    /// A start bit has come to a serial port, for a host that then gives the byte to [`Avr::arrive`]: a
    /// byte that waits in the shift register, behind a full receive buffer, is lost now.
    pub fn start_bit(&mut self, usart: u8) {
        if let Some(usart) = self.usarts.get_mut(usize::from(usart)) {
            usart.start();
        }
    }

    /// A byte has arrived at a serial port, all of it: for a host that listens to the pin itself, bit by bit,
    /// instead of [`Avr::receive`]. An interrupt that it causes comes at once, as after an event of the chip
    /// itself, so this belongs between two instructions.
    pub fn arrive(&mut self, usart: u8, arrived: Arrived) {
        if let Some(usart) = self.usarts.get_mut(usize::from(usart)) {
            usart.arrived(&mut self.cpu, arrived);
            self.serve_interrupt();
        }
    }

    /// Starts the program again. As in avr8js, only PC, SP and the pending interrupts are reset; the serial
    /// ports also drop the bytes that wait to be sent or read.
    pub fn reset(&mut self) {
        self.cpu.restart();
        for usart in &mut self.usarts {
            usart.reset(&mut self.cpu);
        }
    }

    /// What happens between two instructions: every event that is due, then an interrupt. It does not wait
    /// for answers; a host that has any uses [`Avr::run`] or the two halves.
    pub fn tick(&mut self) {
        while self.fire_events() {}
        self.serve_interrupt();
    }

    /// The first half of [`Avr::tick`]: the events that are due, in the order of their cycles, and within a
    /// cycle first the timers by their number, then the others, the newest first. It stops with true at one
    /// that asks something a host has said it would answer ([`Twi::attached`]), because the answer can change
    /// which interrupt comes now. So:
    ///
    /// ```
    /// # let mut avr = eon_prova_avr::Avr::atmega328p(&[], 16_000_000);
    /// # let mut outputs = Vec::new();
    /// avr.instruction();
    /// while avr.fire_events() {
    ///     avr.cpu.take_outputs(&mut outputs); // and answer what they ask
    /// }
    /// avr.serve_interrupt();
    /// ```
    #[must_use = "true: answer the question and call it again, or the rest comes too late"]
    pub fn fire_events(&mut self) -> bool {
        self.look_at_host_writes();
        self.fire_due_events()
    }

    /// A host may write to [`Cpu::data`], which tells nobody.
    fn look_at_host_writes(&mut self) {
        if self.timers.iter().any(|t| t.is_mistaken(&self.cpu)) {
            self.cpu.look_at_timers();
        }
    }

    fn fire_due_events(&mut self) -> bool {
        if self.cpu.timers_stale {
            self.cpu.timers_stale = false;
            for timer in &mut self.timers {
                timer.look_again(&mut self.cpu);
            }
            self.cpu.update_wake();
        }
        if self.cpu.several_are_due() {
            // A timer makes all its steps since the last tick at once, in the cycle of the first of them,
            // whether that one shows or not.
            for timer in &mut self.timers {
                timer.move_to_first_step(&mut self.cpu);
            }
        }
        self.count_clock_edges();
        self.question = false;
        // An event that is added meanwhile is due in a later cycle ([`Cpu::add_event`]), and time stands
        // still here. So nothing can be due but what is in the queue now, and the queue is bounded.
        for _ in 0..self.cpu.events() {
            let Some(event) = self.cpu.take_due_event() else {
                break;
            };
            self.question = self.fire(event);
            self.count_clock_edges();
            if self.question {
                return true;
            }
        }
        self.cpu.boundary = self.cpu.cycles;
        false
    }

    /// The cycle of the next event that can show: something the chip does by itself, without an instruction or
    /// a host. Until then no flag, register or pin changes but the counters of the timers. `None` if nothing
    /// will come. In the middle of a tick ([`Avr::fire_events`]) the cycle may be over. An interrupt that is
    /// already pending is no event.
    ///
    /// A host that lets time pass without instructions, because the chip sleeps, goes to the cycle before this
    /// one first, and then to this one, each time with a [`Avr::tick`]. In one go it would be as in a very long
    /// instruction: a timer that comes back to where it was does not see that it met its compare value.
    pub fn next_event_cycle(&self) -> Option<u64> {
        let timers = self.timers.iter().filter_map(|t| t.next_due(&self.cpu));
        timers.chain(self.cpu.other_due()).min()
    }

    /// The second half of [`Avr::tick`], after [`Avr::fire_events`] has returned false.
    pub fn serve_interrupt(&mut self) {
        if let Some(interrupt) = self.cpu.next_interrupt() {
            self.cpu.interrupt(interrupt.address);
            let enabled = self.cpu.data[usize::from(interrupt.enable_register)];
            if enabled & interrupt.enable_mask == 0 {
                // Then a timer does not expect that its flag is cleared.
                self.cpu.look_at_timers();
            }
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

    /// True if a host has to answer.
    fn fire(&mut self, event: Event) -> bool {
        let Avr { cpu, ports, .. } = self;
        match event {
            Event::Host(id) => cpu.emit(Signal::Host(id)),
            Event::Timer(i) => {
                if let Some(timer) = self.timers.get_mut(usize::from(i)) {
                    timer.step(cpu, ports);
                }
            }
            Event::TinyTimer => {
                if let Some(timer) = &mut self.tiny_timer {
                    timer.step(cpu, ports);
                }
            }
            Event::UsartSent(i) => {
                if let Some(usart) = self.usarts.get_mut(usize::from(i)) {
                    usart.sent(cpu);
                }
            }
            Event::UsartReceived { usart, value } => {
                if let Some(usart) = self.usarts.get_mut(usize::from(usart)) {
                    usart.received(cpu, value);
                }
            }
            Event::SpiDone { spi, value } => {
                if let Some(spi) = self.spis.get_mut(usize::from(spi)) {
                    spi.complete(cpu, value);
                }
            }
            Event::Twi {
                twi,
                control,
                status,
                data,
            } => {
                let twi = self.twis.get_mut(usize::from(twi));
                return twi.is_some_and(|twi| twi.begin(cpu, control, status, data));
            }
            Event::AdcDone { result, .. } => {
                if let Some(adc) = &mut self.adc {
                    adc.complete(cpu, result);
                }
            }
            Event::AdcOff => {
                if let Some(adc) = &mut self.adc {
                    adc.complete(cpu, 0);
                }
            }
            Event::EepromDisarm => {
                if let Some(eeprom) = &mut self.eeprom {
                    eeprom.disarm(cpu);
                }
            }
            Event::EepromReady => {
                if let Some(eeprom) = &mut self.eeprom {
                    eeprom.ready(cpu);
                }
            }
            Event::Watchdog => {
                if let Some(watchdog) = &mut self.watchdog {
                    watchdog.check(cpu, &self.clock);
                }
            }
        }
        false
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

    /// Runs until `cycles` is reached, or an output waits to be taken. It can stop with a question in the
    /// middle of a [`Avr::tick`] ([`Avr::fire_events`]). Answers given before the next call come in time: that
    /// one first does the rest of the tick, even if `cycles` is already reached.
    pub fn run(&mut self, cycles: u64) {
        self.look_at_host_writes();
        if self.question && self.cpu.outputs().is_empty() {
            self.tick_until_question();
        }
        while self.cpu.cycles < cycles && self.cpu.outputs().is_empty() {
            self.instruction();
            if self.cpu.cycles >= self.cpu.wake {
                self.tick_until_question();
            } else {
                self.cpu.boundary = self.cpu.cycles;
            }
        }
    }

    fn tick_until_question(&mut self) {
        if !self.fire_due_events() {
            self.serve_interrupt();
        }
    }
}
