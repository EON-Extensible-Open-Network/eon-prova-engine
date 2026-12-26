// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The counterpart of `oracle/lib/machine.mjs`: the same chip, driven by the same stimulus, with the same
//! log and the same state hash.

use eon_prova_avr::{AdcInput, Avr, Output, Signal, TwiAction, WatchdogConfig, CLOCK, WATCHDOG};

use crate::record::{Device, Event, Record, Stimulus};

const PRIME: u32 = 0x0100_0193;

/// FNV-1a.
pub fn hash(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let step = |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(PRIME);
    bytes.into_iter().fold(0x811c_9dc5, step)
}

/// Reading TCNT brings its register up to date, so what the register holds in between says nothing.
const TCNT: [usize; 3] = [0x46, 0x84, 0xb2];

pub struct Replay<'a> {
    pub avr: Avr,
    record: &'a Record,
    stimuli: std::slice::Iter<'a, Stimulus>,
    expected: std::slice::Iter<'a, Event>,
    devices: Vec<Device>,
    /// The device that was addressed last, if it answered.
    device: Option<usize>,
    /// The next byte written to it is its register pointer.
    first: bool,
    transfers: usize,
    outputs: Vec<Output>,
    /// Events that were as recorded.
    pub events: usize,
}

impl<'a> Replay<'a> {
    pub fn new(record: &'a Record, flash: &[u16]) -> Replay<'a> {
        let mut avr = if record.chip == 1 {
            Avr::atmega328p(flash, record.clock_hz)
        } else {
            let mut avr = Avr::new(flash, 0x2100);
            avr.add_clock(CLOCK, record.clock_hz);
            avr.add_watchdog(WatchdogConfig {
                interrupt: 0x18,
                ..WATCHDOG
            });
            avr
        };
        for twi in &mut avr.twis {
            twi.attached = true;
        }
        let replay = Replay {
            avr,
            record,
            stimuli: record.stimuli.iter(),
            expected: record.events.iter(),
            devices: record.devices.clone(),
            device: None,
            first: false,
            transfers: 0,
            outputs: Vec::new(),
            events: 0,
        };
        assert_eq!(replay.state().len(), record.data_len + replay.rest());
        replay
    }

    /// Bytes of [`Replay::state`] behind the data.
    fn rest(&self) -> usize {
        2 * self.avr.timers.len() + 12
    }

    /// What the state hash is made of.
    pub fn state(&self) -> Vec<u8> {
        let cpu = &self.avr.cpu;
        let mut state = cpu.data[..=usize::from(cpu.ram_end())].to_vec();
        for (timer, address) in self.avr.timers.iter().zip(TCNT) {
            state[address] = 0;
            state.extend(timer.counter(cpu).to_le_bytes());
        }
        state.extend(cpu.pc.to_le_bytes());
        state.extend(cpu.cycles.to_le_bytes());
        state
    }

    pub fn is_over(&self) -> bool {
        self.avr.cpu.cycles >= self.record.run_cycles
    }

    /// Where the next stimulus is due, or the end.
    pub fn next_stop(&self) -> u64 {
        let next = self.stimuli.as_slice().first();
        next.map_or(u64::MAX, |s| s.cycle)
            .min(self.record.run_cycles)
    }

    /// Applies the stimuli that are due, runs until `limit`, but at least one instruction, and answers.
    pub fn run(&mut self, limit: u64) -> Result<(), String> {
        self.apply_stimuli()?;
        self.avr.run(limit.max(self.avr.cpu.cycles + 1));
        while !self.avr.cpu.outputs().is_empty() {
            self.hear()?;
            self.avr.run(self.avr.cpu.cycles); // what is left of the last tick
        }
        Ok(())
    }

    fn apply_stimuli(&mut self) -> Result<(), String> {
        while let Some(s) = self.stimuli.as_slice().first() {
            if s.cycle > self.avr.cpu.cycles {
                break;
            }
            self.stimuli.next();
            match s.kind {
                1 => self.avr.set_pin(s.a, s.b, s.c != 0),
                2 => {
                    let accepted = self.avr.receive(s.a, s.c);
                    let now = self.avr.cpu.cycles;
                    self.happened(now, [3, s.a, s.c, u8::from(accepted)])?;
                }
                kind => {
                    let Some(adc) = &mut self.avr.adc else {
                        return Err("this chip has no ADC".into());
                    };
                    match kind {
                        3 => adc.channel_values[usize::from(s.a)] = s.value,
                        4 => adc.avcc = s.value,
                        5 => adc.aref = s.value,
                        _ => return Err(format!("unknown stimulus {kind}")),
                    }
                }
            }
        }
        Ok(())
    }

    /// Writes down what the chip has said, and answers it.
    fn hear(&mut self) -> Result<(), String> {
        let mut outputs = std::mem::take(&mut self.outputs);
        self.avr.cpu.take_outputs(&mut outputs);
        for output in &outputs {
            let event = match output.signal {
                Signal::Port {
                    port, value, ddr, ..
                } => [1, port, value, ddr],
                Signal::SerialSent { value, .. } => {
                    [2, 0, value, self.avr.cpu.data[0xc1] & 1] // TXB8
                }
                Signal::SerialReceived { value, .. } => [4, 0, value, 0],
                Signal::SpiStarted { spi, value } => {
                    let answers = &self.record.spi_answers;
                    let answer = answers.get(self.transfers).copied();
                    let answer = answer.unwrap_or(value ^ self.record.spi_xor);
                    self.transfers += 1;
                    self.avr.spis[usize::from(spi)].answer(&mut self.avr.cpu, answer);
                    [5, 0, value, answer]
                }
                Signal::Twi { action, .. } => self.answer_twi(action),
                Signal::AdcStarted(input) => match input {
                    AdcInput::SingleEnded(channel) => [12, 0, channel, 0],
                    AdcInput::Differential { .. } => [12, 1, 0, 0],
                    AdcInput::Constant { .. } => [12, 2, 0, 0],
                    AdcInput::Temperature => [12, 3, 0, 0],
                },
                Signal::WatchdogReset => [17, 0, 0, 0],
                Signal::SerialConfig { .. } | Signal::ClockPrescaler(_) | Signal::Host(_) => {
                    continue;
                }
            };
            self.happened(output.at, event)?;
        }
        self.outputs = outputs;
        Ok(())
    }

    fn answer_twi(&mut self, action: TwiAction) -> [u8; 4] {
        let Avr { cpu, twis, .. } = &mut self.avr;
        let twi = &mut twis[0];
        let device = self.device.map(|i| &mut self.devices[i]);
        match action {
            TwiAction::Start { repeated } => {
                twi.complete_start(cpu);
                [7, u8::from(repeated), 0, 0]
            }
            TwiAction::Connect { address, write } => {
                self.device = self.devices.iter().position(|d| d.address == address);
                self.first = write;
                let ack = self.device.is_some();
                twi.complete_connect(cpu, ack);
                [8, address, u8::from(write), u8::from(ack)]
            }
            TwiAction::Write { value } => {
                let first = self.first;
                let ack = device.is_some_and(|device| {
                    if first {
                        self.first = false;
                        device.pointer = value;
                        return true;
                    }
                    let writable = u16::from(device.pointer) < device.write_limit;
                    if writable {
                        device.registers[usize::from(device.pointer)] = value;
                        device.pointer = device.pointer.wrapping_add(1);
                    }
                    writable
                });
                twi.complete_write(cpu, ack);
                [9, 0, value, u8::from(ack)]
            }
            TwiAction::Read { ack } => {
                let value = device.map_or(0xff, |device| {
                    let value = device.registers[usize::from(device.pointer)];
                    device.pointer = device.pointer.wrapping_add(1);
                    value
                });
                twi.complete_read(cpu, value);
                [10, 0, value, u8::from(ack)]
            }
            TwiAction::Stop => {
                self.device = None;
                twi.complete_stop(cpu);
                [11, 0, 0, 0]
            }
        }
    }

    /// Compares an event with the record. The ends of transfers and conversions and the accesses to the
    /// EEPROM are left out: this crate does not report them, but they show in the state.
    fn happened(&mut self, cycle: u64, [kind, a, b, c]: [u8; 4]) -> Result<(), String> {
        let found = Event {
            cycle,
            kind,
            a,
            b,
            c,
        };
        let expected = self.next_event();
        if expected == Some(found) {
            self.events += 1;
            return Ok(());
        }
        Err(format!(
            "event {}: {found:?}, recorded is {expected:?}",
            self.events + 1
        ))
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.expected
            .find(|event| !matches!(event.kind, 6 | 13..=16))
            .copied()
    }
}

/// Which byte of the state has to change, and to what, for its hash to be `expected`. `None` if more than
/// one byte is different.
pub fn wrong_byte(state: &[u8], expected: u32) -> Option<(usize, u8)> {
    const INVERSE: u32 = 0x359c_449b; // of the prime, modulo 2^32
    let mut before = Vec::with_capacity(state.len());
    let mut hash = 0x811c_9dc5_u32;
    for &byte in state {
        before.push(hash);
        hash = (hash ^ u32::from(byte)).wrapping_mul(PRIME);
    }
    let mut after = expected;
    for (i, (&byte, before)) in state.iter().zip(before).enumerate().rev() {
        let mixed = after.wrapping_mul(INVERSE);
        if let Ok(needed) = u8::try_from(mixed ^ before) {
            return Some((i, needed));
        }
        after = mixed ^ u32::from(byte);
    }
    None
}
