// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The `ATmega328P` as a chip of the kernel (docs/architecture.md, sections 1.1, 4.2 to 4.4): the emulator
//! counts cycles and knows bytes, the kernel knows picoseconds and levels.
//!
//! The serial port acts on its pins here, bit by bit. Its bits have due times of their own, in cycles, and
//! are not in the event queue of the emulator, which looks at its events when an instruction is over: a bit
//! would come up to four cycles late, and one that is received would be looked at too late.

use crate::noise::Noise;
use crate::uart::{Format, Frame, Heard, Parity, Receiver, Sender};
use eon_prova_avr::{Adc, AdcInput, AdcReference, Arrived, Avr, Output, Signal};
use eon_prova_kernel::{
    Core, CoreOutput, Diagnostic, Drive, Level, Of, PinIx, PinRole, PinSpec, Sense, Severity, Stop,
    Work,
};
use eon_prova_time::{Clock, Freq, SimTime, Span};

/// Ports as [`Avr::atmega328p`] counts them.
const B: u8 = 0;
const C: u8 = 1;
const D: u8 = 2;

/// The pins of the ports, as they are counted in [`Core::pins`]: the port and the first and last bit.
/// PC6 is RESET here; the fuse that makes it an ordinary pin is not modelled.
const PORTS: [(u8, char, u8); 3] = [(B, 'B', 8), (C, 'C', 6), (D, 'D', 8)];
const IO: usize = 22;
const RXD: usize = 14;
const TXD: usize = 15;
const RESET: usize = IO;
const AREF: usize = IO + 4;

/// Typical for the chip at 5 V (docs/architecture.md, section 2.1).
const OUTPUT: f64 = 1.0 / 25.0;
const PULL_UP: f64 = 1.0 / 35_000.0;
const RESET_PULL_UP: f64 = 1.0 / 45_000.0;

/// The least supply the chip works with.
const LEAST_VOLTS: f64 = 1.8;

/// What has been said once in this simulation: a bit of [`Atmega328p::told`] each.
const TOLD_ADC: u8 = 1;
const TOLD_SPI: u8 = 2;
const TOLD_TWI: u8 = 4;
const TOLD_OPCODE: u8 = 8;
const TOLD_AREF: u8 = 16;

/// SS, MOSI, MISO and SCK; SDA and SCL; and the first pin of port C, as numbers in [`Core::pins`].
const SPI_PINS: [u16; 4] = [2, 3, 4, 5];
const TWI_PINS: [u16; 2] = [12, 13];
const ADC0: u16 = 8;

const FLASH_WORDS: usize = 0x4000;
pub(crate) const FLASH_BYTES: usize = 2 * FLASH_WORDS;
pub(crate) const EEPROM_BYTES: usize = 1024;

/// The number of a pin of a port in [`Core::pins`].
fn pin_of(port: u8, bit: u8) -> Option<usize> {
    let mut first = 0;
    for (number, _, bits) in PORTS {
        if number == port {
            return (bit < bits).then_some(first + usize::from(bit));
        }
        first += usize::from(bits);
    }
    None
}

fn port_of(pin: usize) -> Option<(u8, u8)> {
    let mut first = 0;
    for (number, _, bits) in PORTS {
        if pin < first + usize::from(bits) {
            return Some((number, (pin - first) as u8));
        }
        first += usize::from(bits);
    }
    None
}

pub(crate) fn pin_names() -> Vec<String> {
    pins().into_iter().map(|pin| pin.name).collect()
}

fn pins() -> Vec<PinSpec> {
    let sense = Some(Sense {
        fall: 0.3,
        rise: 0.6,
        of: Of::Supply,
    });
    let pin = |name: String, role, sense| PinSpec { name, role, sense };
    let ports = PORTS.iter().flat_map(|&(_, port, bits)| {
        (0..bits).map(move |bit| pin(format!("P{port}{bit}"), PinRole::Io, sense))
    });
    let mut pins: Vec<PinSpec> = ports.collect();
    pins.extend([
        pin("RESET".into(), PinRole::Io, sense),
        pin("VCC".into(), PinRole::Supply, None),
        pin("GND".into(), PinRole::Ground, None),
        // The Uno joins it to VCC, and the converter takes that for it.
        pin("AVCC".into(), PinRole::Observer, None),
        pin("AREF".into(), PinRole::Io, None),
    ]);
    pins
}

/// What a pin does to its net.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Nothing,
    PullUp,
    Low,
    High,
}

impl Does {
    fn drive(self) -> Drive {
        match self {
            Does::Nothing => Drive::OPEN,
            Does::PullUp => Drive::high(PULL_UP),
            Does::Low => Drive::low(OUTPUT),
            Does::High => Drive::high(OUTPUT),
        }
    }
}

/// From cycles of the chip to those of its oscillator. CLKPR can change how many of these make one of those.
#[derive(Clone, Copy, Debug)]
struct Cycles {
    cycle: u64,
    tick: u64,
    divider: u64,
}

impl Cycles {
    fn from_tick(tick: u64) -> Cycles {
        Cycles {
            cycle: 0,
            tick,
            divider: 1,
        }
    }

    /// A cycle before the last change counts as the one of the change.
    fn tick_of(&self, cycle: u64) -> u64 {
        let since = cycle.saturating_sub(self.cycle);
        self.tick.saturating_add(since.saturating_mul(self.divider))
    }

    /// The first cycle that begins at this tick or later.
    fn cycle_at(&self, tick: u64) -> u64 {
        let since = tick.saturating_sub(self.tick).div_ceil(self.divider);
        self.cycle.saturating_add(since)
    }

    fn change(&mut self, cycle: u64, divider: u16) {
        *self = Cycles {
            cycle,
            tick: self.tick_of(cycle),
            divider: u64::from(divider),
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Without a supply nothing happens.
    Off,
    /// The first instruction is still to come. It is the only one that does not wait for the levels of the
    /// pins, which are known only after it.
    First,
    /// It has been executed. If RESET turns out to be high, the program goes on.
    Unsure,
    Running,
    /// RESET has gone low. At this tick of the oscillator the chip lets go of its pins.
    Falling(u64),
    /// RESET is low.
    Held,
}

/// Something that takes one bit after the other. All times are cycles of the chip.
#[derive(Clone, Copy, Debug)]
struct Shift<T> {
    what: T,
    due: u64,
    bit: u64,
}

#[derive(Clone, Copy, Debug)]
struct Byte {
    value: u16,
    format: Format,
    bit: u64,
}

/// The wire side of the serial port.
#[derive(Clone, Debug, Default)]
struct Serial {
    sender: Option<Shift<Sender>>,
    sending: Level,
    /// The next byte of the chip, told of before the last stop bit of this one is over here.
    waiting: Option<Byte>,
    /// The level of RXD since its last change. A frame begins with one.
    line: Level,
    receiver: Option<Shift<Receiver>>,
    /// When the frame in `receiver` is over.
    end: u64,
    /// A byte that has been heard and is handed over at the end of its last stop bit, as avr8js does. (The chip
    /// says so in the middle of the first one.)
    heard: Option<(u64, Frame)>,
}

impl Serial {
    fn due(&self) -> u64 {
        let sender = self.sender.map_or(u64::MAX, |s| s.due);
        let receiver = self.receiver.map_or(u64::MAX, |r| r.due);
        let heard = self.heard.map_or(u64::MAX, |h| h.0);
        sender.min(receiver).min(heard)
    }

    fn send(&mut self, cycle: u64, byte: Byte) {
        let mut what = Sender::new(byte.format, byte.value);
        self.sending = what.next().unwrap_or(Level::High);
        self.sender = Some(Shift {
            what,
            due: cycle + byte.bit,
            bit: byte.bit,
        });
    }

    /// Puts the next bit on the line if it is time for it.
    fn shift_out(&mut self, cycle: u64) {
        let Some(sender) = self.sender.as_mut().filter(|s| s.due <= cycle) else {
            return;
        };
        let due = sender.due;
        if let Some(level) = sender.what.next() {
            self.sending = level;
            sender.due += sender.bit;
        } else {
            self.sender = None;
            if let Some(byte) = self.waiting.take() {
                self.send(due, byte);
            }
        }
    }

    /// Looks at the line if it is time for it.
    fn listen(&mut self, cycle: u64) {
        let line = self.line;
        let Some(receiver) = self.receiver.as_mut().filter(|r| r.due <= cycle) else {
            return;
        };
        match receiver.what.hear(line) {
            Heard::More => receiver.due += receiver.bit,
            Heard::Nothing => self.receiver = None,
            Heard::Frame(frame) => {
                self.receiver = None;
                self.heard = Some((self.end, frame));
            }
        }
    }
}

/// A conversion of the ADC that waits for voltages.
#[derive(Clone, Copy, Debug)]
struct Reading {
    /// Of the sample of the input. The next one is of AREF.
    ticket: u16,
    /// When the chip holds the input.
    cycle: u64,
    channel: Option<u8>,
    /// Volts, `None` until they are known.
    input: Option<f64>,
    reference: Option<f64>,
}

/// The chip with its program.
#[derive(Clone)]
pub(crate) struct Atmega328p {
    avr: Avr,
    hz: u32,
    pins: Vec<PinSpec>,
    clock: Clock,
    cycles: Cycles,
    state: State,
    /// What the pins read, RESET last.
    levels: [Level; IO + 1],
    /// PORT and DDR as the emulator has reported them last, with the timers in place of PORT where they
    /// have taken a pin.
    ports: [(u8, u8); 3],
    does: [Does; IO],
    serial: Serial,
    /// The length of a bit, as it was announced last.
    announced: Option<Span>,
    /// Kept through a reset: see [`TOLD_ADC`].
    told: u8,
    outputs: Vec<Output>,
    /// Between its supply and its ground pin.
    volts: f64,
    reading: Option<Reading>,
    ticket: u16,
    /// What an analog pin reads that nothing drives.
    noise: Noise,
    /// AREF was the reference and nothing holds it. Said at the next action.
    no_reference: bool,
}

impl Atmega328p {
    /// `flash` in words. `hz` is the frequency on the crystal, `freq` the one it really has.
    pub fn new(flash: &[u16], eeprom: &[u8], hz: u32, freq: Freq, noise: Noise) -> Atmega328p {
        let mut avr = Avr::atmega328p(flash, hz);
        if let Some(own) = &mut avr.eeprom {
            for (byte, &value) in own.memory.iter_mut().zip(eeprom) {
                *byte = value;
            }
        }
        Atmega328p {
            avr,
            hz,
            pins: pins(),
            clock: Clock::new(SimTime::ZERO, freq),
            cycles: Cycles::from_tick(0),
            state: State::First,
            levels: [Level::Low; IO + 1],
            ports: [(0, 0); 3],
            does: [Does::Nothing; IO],
            serial: Serial::default(),
            announced: None,
            told: 0,
            outputs: Vec::new(),
            volts: 0.0,
            reading: None,
            ticket: 0,
            noise,
            no_reference: false,
        }
    }

    /// A conversion begins (datasheet, 23.4 to 23.7). What is inside the chip is known; for the rest the
    /// kernel is asked at the instant at which the chip holds its input.
    fn convert(&mut self, now: u64, input: AdcInput, out: &mut Vec<CoreOutput>) {
        let Some(adc) = &self.avr.adc else { return };
        let reference = match adc.reference(&self.avr.cpu) {
            AdcReference::Aref => None,
            AdcReference::Internal1V1 => Some(1.1),
            AdcReference::Internal2V56 => Some(2.56),
            AdcReference::Avcc | AdcReference::Reserved => Some(self.volts),
        };
        let cycle = adc.sample_at().unwrap_or(now);
        let channel = match input {
            AdcInput::SingleEnded(channel @ 0..=5) => Some(channel),
            _ => None,
        };
        // ADC6 and ADC7 have no pin on the chip of an Uno: nothing drives them.
        let input = input.inner_volts();
        let input = input.or_else(|| channel.is_none().then(|| self.floating()));
        self.reading = Some(Reading {
            ticket: 0,
            cycle,
            channel,
            input,
            reference,
        });
        self.ask(now, out);
    }

    fn floating(&mut self) -> f64 {
        self.noise.fraction() * self.volts
    }

    /// Asks for the voltages that are missing; what was asked before counts no more.
    fn ask(&mut self, now: u64, out: &mut Vec<CoreOutput>) {
        self.ticket = self.ticket.wrapping_add(2);
        let ticket = self.ticket;
        let Some(reading) = &mut self.reading else {
            return;
        };
        reading.ticket = ticket;
        let Reading {
            cycle,
            channel,
            input,
            reference,
            ..
        } = *reading;
        let at = self.at(cycle.max(now));
        if let (None, Some(channel)) = (input, channel) {
            let pin = PinIx(ADC0 + u16::from(channel));
            out.push(CoreOutput::Sample { at, pin, ticket });
        }
        if reference.is_none() {
            let (pin, ticket) = (PinIx(AREF as u16), ticket.wrapping_add(1));
            out.push(CoreOutput::Sample { at, pin, ticket });
        }
        self.answer();
    }

    fn answer(&mut self) {
        let Some(Reading {
            input: Some(input),
            reference: Some(reference),
            ..
        }) = self.reading
        else {
            return;
        };
        self.reading = None;
        if let Some(adc) = &mut self.avr.adc {
            adc.answer(&mut self.avr.cpu, Adc::code(input, reference));
        }
    }

    fn at(&self, cycle: u64) -> SimTime {
        self.clock.at(self.cycles.tick_of(cycle))
    }

    fn set(&mut self, at: SimTime, pin: usize, does: Does, out: &mut Vec<CoreOutput>) {
        if std::mem::replace(&mut self.does[pin], does) != does {
            let (pin, drive) = (PinIx(pin as u16), does.drive());
            out.push(CoreOutput::Drive { at, pin, drive });
        }
    }

    /// What the registers make of a pin. An enabled receiver or transmitter takes its pin from the port;
    /// the transmitter gives it back when its last byte is out.
    fn wanted(&self, pin: usize) -> Does {
        let Some((port, bit)) = port_of(pin) else {
            return Does::Nothing;
        };
        let (value, ddr) = self.ports[usize::from(port)];
        let [value, output] = [value, ddr].map(|register| register >> bit & 1 != 0);
        let usart = &self.avr.usarts[0];
        let output = match pin {
            RXD => output && !usart.rx_enabled(&self.avr.cpu),
            TXD if self.serial.sender.is_some() => {
                return if self.serial.sending.is_high() {
                    Does::High
                } else {
                    Does::Low
                };
            }
            TXD if usart.tx_enabled(&self.avr.cpu) => return Does::High,
            _ => output,
        };
        match (output, value) {
            (true, true) => Does::High,
            (true, false) => Does::Low,
            (false, true) => Does::PullUp,
            (false, false) => Does::Nothing,
        }
    }

    fn look_at_pin(&mut self, at: SimTime, pin: usize, out: &mut Vec<CoreOutput>) {
        self.set(at, pin, self.wanted(pin), out);
    }

    /// Hands on what the emulator has to say.
    fn take_outputs(&mut self, out: &mut Vec<CoreOutput>) {
        if self.avr.cpu.outputs().is_empty() {
            return;
        }
        let mut outputs = std::mem::take(&mut self.outputs);
        self.avr.cpu.take_outputs(&mut outputs);
        for output in &outputs {
            let (cycle, at) = (output.at, self.at(output.at));
            match output.signal {
                Signal::Port {
                    port, value, ddr, ..
                } => {
                    let old = std::mem::replace(&mut self.ports[usize::from(port)], (value, ddr));
                    let mut changed = old.0 ^ value | old.1 ^ ddr;
                    while changed != 0 {
                        let bit = changed.trailing_zeros() as u8;
                        changed &= changed - 1;
                        if let Some(pin) = pin_of(port, bit) {
                            self.look_at_pin(at, pin, out);
                        }
                    }
                }
                Signal::SerialSent { value, .. } => self.send(cycle, value, out),
                Signal::SerialConfig { .. } => {
                    for pin in [RXD, TXD] {
                        self.look_at_pin(at, pin, out);
                    }
                    self.announce(at, out);
                }
                Signal::ClockPrescaler(divider) => {
                    self.cycles.change(cycle, divider);
                    self.ask(cycle, out);
                    self.announce(at, out);
                }
                Signal::AdcStarted(input) => self.convert(cycle, input, out),
                // The other triggers of the converter, the two-wire bus and SPI are not on the pins yet. The emulator goes on
                // without an answer: 0 V, nobody there, zeros. A person is told once.
                Signal::AdcTrigger(_) => {
                    let code = Diagnostic::ADC_NOT_SIMULATED;
                    self.tell(TOLD_ADC, at, code, vec![], vec![], out);
                }
                Signal::SpiStarted { .. } => {
                    let code = Diagnostic::SPI_NOT_SIMULATED;
                    self.tell(TOLD_SPI, at, code, SPI_PINS.into(), vec![], out);
                }
                Signal::Twi { .. } => {
                    let code = Diagnostic::TWI_NOT_SIMULATED;
                    self.tell(TOLD_TWI, at, code, TWI_PINS.into(), vec![], out);
                }
                Signal::BadOpcode { address, word } => {
                    let values = vec![f64::from(address), f64::from(word)];
                    let code = Diagnostic::BAD_OPCODE;
                    self.tell(TOLD_OPCODE, at, code, vec![], values, out);
                }
                Signal::SerialReceived { .. } | Signal::WatchdogReset | Signal::Host(_) => {}
            }
        }
        self.outputs = outputs;
    }

    /// A warning, unless this one of the [`TOLD_ADC`] bits has been told.
    fn tell(
        &mut self,
        which: u8,
        at: SimTime,
        code: &'static str,
        pins: Vec<u16>,
        values: Vec<f64>,
        out: &mut Vec<CoreOutput>,
    ) {
        if self.told & which == 0 {
            self.told |= which;
            let what = Diagnostic {
                code,
                severity: Severity::Warning,
                pins,
                other: None,
                values,
            };
            out.push(CoreOutput::Note { at, what });
        }
    }

    fn format(&self) -> Format {
        let (usart, cpu) = (&self.avr.usarts[0], &self.avr.cpu);
        Format {
            data_bits: usart.bits_per_char(cpu),
            parity: match (usart.parity_enabled(cpu), usart.parity_odd(cpu)) {
                (false, _) => Parity::None,
                (true, false) => Parity::Even,
                (true, true) => Parity::Odd,
            },
            stop_bits: usart.stop_bits(cpu),
        }
    }

    /// The chip has put a byte into its shift register.
    fn send(&mut self, cycle: u64, value: u8, out: &mut Vec<CoreOutput>) {
        let usart = &self.avr.usarts[0];
        let ninth = u16::from(usart.sending_ninth()) << 8;
        let byte = Byte {
            value: ninth | u16::from(value),
            format: self.format(),
            bit: u64::from(usart.bit_cycles(&self.avr.cpu)),
        };
        if self.serial.sender.is_none() {
            self.serial.send(cycle, byte);
        } else {
            self.serial.waiting = Some(byte);
        }
        self.look_at_pin(self.at(cycle), TXD, out);
    }

    /// Tells a serial monitor that is set to "auto" how long a bit is.
    fn announce(&mut self, at: SimTime, out: &mut Vec<CoreOutput>) {
        let (usart, cpu) = (&self.avr.usarts[0], &self.avr.cpu);
        if usart.tx_enabled(cpu) || usart.rx_enabled(cpu) {
            let ticks = u64::from(usart.bit_cycles(cpu)) * self.cycles.divider;
            let bit = Clock::new(SimTime::ZERO, self.clock.freq()).at(ticks);
            let bit = bit.since(SimTime::ZERO);
            if self.announced.replace(bit) != Some(bit) {
                out.push(CoreOutput::Baud { at, uart: 0, bit });
            }
        }
    }

    /// The level of RXD has changed.
    fn hear(&mut self, at: SimTime, level: Level) {
        self.serial.line = level;
        let (usart, cpu) = (&self.avr.usarts[0], &self.avr.cpu);
        let idle = self.serial.receiver.is_none() && self.state == State::Running;
        if level.is_high() || !idle || !usart.rx_enabled(cpu) {
            return;
        }
        let start = self.cycles.cycle_at(self.clock.edge_at_or_after(at));
        let bit = u64::from(usart.bit_cycles(cpu));
        self.serial.end = start + usart.char_cycles(cpu);
        self.serial.receiver = Some(Shift {
            what: Receiver::new(self.format()),
            due: start + bit / 2,
            bit,
        });
        self.avr.start_bit(0);
    }

    /// The serial port does what is due at `cycle`. That is at the start of the next instruction, or while
    /// the last one was still under way.
    fn act_on_wire(&mut self, cycle: u64, out: &mut Vec<CoreOutput>) {
        self.serial.shift_out(cycle);
        self.look_at_pin(self.at(cycle), TXD, out);
        if !self.avr.usarts[0].rx_enabled(&self.avr.cpu) {
            (self.serial.receiver, self.serial.heard) = (None, None);
            return;
        }
        if let Some((_, frame)) = self.serial.heard.filter(|h| h.0 <= cycle) {
            self.serial.heard = None;
            let arrived = Arrived {
                value: frame.value,
                framing_error: frame.framing_error,
                parity_error: frame.parity_error,
            };
            self.avr.arrive(0, arrived);
            self.take_outputs(out);
        }
        self.serial.listen(cycle);
    }

    fn reset_pin(&mut self, at: SimTime, level: Level) {
        self.levels[RESET] = level;
        let next = self.clock.edge_at_or_after(at.after(Span::from_ps(1)));
        self.state = match (self.state, level) {
            (State::Unsure, Level::High) if at == SimTime::ZERO => State::Running,
            (State::Unsure | State::Held, Level::High) => {
                self.start_again(next);
                State::Running
            }
            (State::Running, Level::Low) => State::Falling(next),
            (state, _) => state,
        };
    }

    /// Everything as after a reset but the memories.
    fn start_again(&mut self, tick: u64) {
        /// Of the registers r0 to r31, and of the RAM.
        const REGISTERS: usize = 32;
        const RAM: usize = 0x100;
        let old = &self.avr;
        let mut avr = Avr::atmega328p(old.cpu.flash(), self.hz);
        let end = usize::from(old.cpu.ram_end());
        avr.cpu.data[..REGISTERS].copy_from_slice(&old.cpu.data[..REGISTERS]);
        avr.cpu.data[RAM..=end].copy_from_slice(&old.cpu.data[RAM..=end]);
        if let (Some(new), Some(old)) = (&mut avr.eeprom, &old.eeprom) {
            new.memory.clone_from(&old.memory);
        }
        for (pin, level) in self.levels.iter().enumerate() {
            if let Some((port, bit)) = port_of(pin).filter(|_| level.is_high()) {
                avr.set_pin(port, bit, true);
            }
        }
        avr.cpu.take_outputs(&mut Vec::new());
        self.avr = avr;
        self.cycles = Cycles::from_tick(tick);
        self.ports = [(0, 0); 3];
        self.serial = Serial::default();
        self.reading = None;
    }
}

impl Core for Atmega328p {
    fn pins(&self) -> &[PinSpec] {
        &self.pins
    }

    fn next_at(&self) -> SimTime {
        match self.state {
            State::Off | State::Unsure | State::Held => SimTime::NEVER,
            State::First => SimTime::ZERO,
            State::Falling(tick) => self.clock.at(tick),
            State::Running => self.at(self.avr.cpu.cycles.min(self.serial.due())),
        }
    }

    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop {
        // The first cycle that is later than the limit.
        let after = self.clock.edge_at_or_after(limit.after(Span::from_ps(1)));
        if std::mem::take(&mut self.no_reference) {
            let (code, pins) = (Diagnostic::FLOATING_INPUT, vec![AREF as u16]);
            self.tell(TOLD_AREF, self.next_at(), code, pins, vec![], out);
        }
        while self.next_at() <= limit {
            if work.is_empty() {
                return Stop::Budget;
            }
            let cycle = self.avr.cpu.cycles;
            let due = self.serial.due();
            if let State::Falling(tick) = self.state {
                work.take(1);
                let at = self.clock.at(tick);
                for pin in 0..IO {
                    self.set(at, pin, Does::Nothing, out);
                }
                self.start_again(tick);
                self.state = if self.levels[RESET].is_high() {
                    State::Running
                } else {
                    State::Held
                };
            } else if due <= cycle {
                work.take(1);
                self.act_on_wire(due, out);
            } else {
                let first = self.state == State::First;
                if first {
                    out.push(CoreOutput::Drive {
                        at: SimTime::ZERO,
                        pin: PinIx(RESET as u16),
                        drive: Drive::high(RESET_PULL_UP),
                    });
                }
                let end = if first {
                    1
                } else {
                    self.cycles.cycle_at(after).min(due)
                };
                self.avr.run(end.min(cycle.saturating_add(work.left())));
                work.take(self.avr.cpu.cycles - cycle);
                self.take_outputs(out);
                if first {
                    self.state = State::Unsure;
                }
            }
            if !out.is_empty() {
                return Stop::Output;
            }
        }
        Stop::Limit
    }

    fn input(&mut self, at: SimTime, pins: &[(PinIx, Level)]) {
        for &(PinIx(pin), level) in pins {
            let pin = usize::from(pin);
            if let Some((port, bit)) = port_of(pin) {
                self.levels[pin] = level;
                self.avr.set_pin(port, bit, level.is_high());
                if pin == RXD {
                    self.hear(at, level);
                }
            } else if pin == RESET {
                self.reset_pin(at, level);
            }
        }
    }

    fn sampled(&mut self, _at: SimTime, ticket: u16, volts: Option<f64>) {
        let Some(mut reading) = self.reading else {
            return;
        };
        if ticket == reading.ticket {
            reading.input = Some(volts.unwrap_or_else(|| self.floating()));
        } else if ticket == reading.ticket.wrapping_add(1) {
            // The reference input is a resistor of 32 kilohm to ground (datasheet, 28.8): 0 V.
            reading.reference = Some(volts.unwrap_or(0.0));
            self.no_reference |= volts.is_none();
        }
        self.reading = Some(reading);
        self.answer();
    }

    fn supply(&mut self, _at: SimTime, volts: f64) {
        self.volts = volts;
        if volts < LEAST_VOLTS {
            self.state = State::Off;
        }
    }

    fn boxed_clone(&self) -> Option<Box<dyn Core>> {
        Some(Box::new(self.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_needs_enough_volts() {
        for (volts, next) in [
            (0.0, SimTime::NEVER),
            (1.7, SimTime::NEVER),
            (3.3, SimTime::ZERO),
        ] {
            let mut chip = Atmega328p::new(
                &[],
                &[],
                16_000_000,
                Freq::hz(16_000_000).unwrap(),
                Noise::new(0, ""),
            );
            chip.supply(SimTime::ZERO, volts);
            assert_eq!(chip.next_at(), next);
        }
    }

    #[test]
    fn a_cycle_begins_at_a_tick_of_the_oscillator_and_the_other_way_round() {
        let mut cycles = Cycles::from_tick(100);
        cycles.change(10, 4);
        cycles.change(20, 256);
        assert_eq!(
            [10, 20, 21, 30].map(|c| cycles.tick_of(c)),
            [150, 150, 406, 2710]
        );
        for (tick, cycle) in [(0, 20), (150, 20), (151, 21), (406, 21), (407, 22)] {
            assert_eq!(cycles.cycle_at(tick), cycle);
        }
        // Whatever a host or a program makes of it, nothing overflows.
        assert_eq!(cycles.tick_of(u64::MAX), u64::MAX);
        assert!(cycles.cycle_at(u64::MAX) > 1 << 55);
    }
}
