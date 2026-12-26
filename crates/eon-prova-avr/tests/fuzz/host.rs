// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What the world does to a chip. Everything here depends only on the outputs, in their order, and on
//! its own generator, never on how the time is cut into slices.

use eon_prova_avr::{Avr, Event, Output, Signal, TwiAction};

use crate::rng::Random;

#[derive(Clone, Copy)]
enum Answer {
    Spi(u8, u8),
    Twi(u8, TwiAction, bool, u8),
    Adc(u16),
}

fn give(avr: &mut Avr, answer: Answer) {
    let Avr {
        cpu,
        spis,
        twis,
        adc,
        ..
    } = avr;
    match answer {
        Answer::Spi(i, value) => {
            if let Some(spi) = spis.get_mut(usize::from(i)) {
                spi.answer(cpu, value);
            }
        }
        Answer::Twi(i, action, ack, value) => {
            let Some(twi) = twis.get_mut(usize::from(i)) else {
                return;
            };
            match action {
                TwiAction::Start { .. } => twi.complete_start(cpu),
                TwiAction::Connect { .. } => twi.complete_connect(cpu, ack),
                TwiAction::Write { .. } => twi.complete_write(cpu, ack),
                TwiAction::Read { .. } => twi.complete_read(cpu, value),
                TwiAction::Stop => twi.complete_stop(cpu),
            }
        }
        Answer::Adc(result) => {
            if let Some(adc) = adc {
                adc.answer(cpu, result);
            }
        }
    }
}

pub struct Host {
    random: Random,
    registers: &'static [u16],
    late: Vec<Answer>,
    buffer: Vec<Output>,
    /// Cycles the host has let pass without instructions.
    pub jumped: u64,
}

impl Host {
    pub fn new(seed: u64, registers: &'static [u16], avr: &mut Avr) -> Host {
        let mut host = Host {
            random: Random(seed),
            registers,
            late: Vec::new(),
            buffer: Vec::new(),
            jumped: 0,
        };
        if let Some(twi) = avr.twis.first_mut() {
            twi.attached = host.random.one_in(2);
        }
        host.analog(avr);
        host
    }

    fn analog(&mut self, avr: &mut Avr) {
        let Some(adc) = &mut avr.adc else {
            return;
        };
        let odd = [0.0, -1.0, 5.0, 1e300, f64::NAN, f64::INFINITY];
        for volts in &mut adc.channel_values {
            *volts = if self.random.one_in(4) {
                self.random.pick(&odd)
            } else {
                self.random.below(5000) as f64 / 1000.0
            };
        }
        adc.aref = self.random.pick(&[5.0, 3.3, 0.0]);
    }

    /// The first, second, third or no answer to a question.
    fn answer(&mut self, avr: &mut Avr, answer: Answer) {
        match self.random.below(8) {
            0..4 => give(avr, answer),
            4 => {
                give(avr, answer);
                give(avr, answer);
            }
            5 => self.late.push(answer),
            6 => {
                give(avr, answer);
                self.late.push(answer);
            }
            _ => {}
        }
        self.late.truncate(32);
    }

    /// Takes the outputs and answers them, also those that the answers make. `seen` gets each.
    pub fn hear(&mut self, avr: &mut Avr, mut seen: impl FnMut(Output)) {
        let mut buffer = std::mem::take(&mut self.buffer);
        // An answer can make outputs, which are never questions: two rounds are enough, four allowed.
        for _ in 0..4 {
            if avr.cpu.outputs().is_empty() {
                break;
            }
            avr.cpu.take_outputs(&mut buffer);
            for &output in &buffer {
                seen(output);
                match output.signal {
                    Signal::SpiStarted { spi, value } => {
                        let back = value ^ self.random.byte();
                        self.answer(avr, Answer::Spi(spi, back));
                    }
                    Signal::Twi { twi, action } => {
                        let ack = self.random.one_in(2);
                        let value = self.random.byte();
                        self.answer(avr, Answer::Twi(twi, action, ack, value));
                    }
                    Signal::AdcStarted(_) => {
                        let result = self.random.word() >> self.random.below(7);
                        self.answer(avr, Answer::Adc(result));
                    }
                    _ => {}
                }
            }
        }
        assert!(
            avr.cpu.outputs().is_empty(),
            "answers make outputs without end"
        );
        self.buffer = buffer;
    }

    /// Something happens between two slices. The number of cycles until the next time.
    pub fn act(&mut self, avr: &mut Avr) -> u64 {
        for answer in std::mem::take(&mut self.late) {
            if self.random.one_in(2) {
                give(avr, answer);
            } else {
                self.late.push(answer);
            }
        }
        for _ in 0..=self.random.below(3) {
            self.one(avr);
        }
        let limit = self.random.pick(&[4, 64, 512, 4096]);
        1 + self.random.below(limit)
    }

    fn one(&mut self, avr: &mut Avr) {
        match self.random.below(40) {
            0..10 => {
                let ports = avr.ports.len().max(1) as u64;
                for _ in 0..=self.random.below(7) {
                    let port = self.random.below(ports) as u8;
                    // The clock pins of the timers more often: PD4, PD5, PB2.
                    let pin = if self.random.one_in(2) {
                        self.random.pick(&[2, 4, 5])
                    } else {
                        self.random.below(8) as u8
                    };
                    avr.set_pin(port, pin, self.random.one_in(2));
                    self.hear(avr, |_| {});
                }
            }
            10..14 => {
                let byte = self.random.byte();
                avr.receive(0, byte);
            }
            14 => {
                if let Some(twi) = avr.twis.first_mut() {
                    twi.attached ^= true;
                }
            }
            15 => avr.reset(),
            // An answer that nobody asked for.
            16 => {
                let value = self.random.byte();
                let answer = match self.random.below(3) {
                    0 => Answer::Spi(0, value),
                    1 => Answer::Adc(u16::from(value) << 4),
                    _ => {
                        let action = self.random.pick(&[
                            TwiAction::Start { repeated: false },
                            TwiAction::Connect {
                                address: 0,
                                write: true,
                            },
                            TwiAction::Write { value: 0 },
                            TwiAction::Read { ack: true },
                            TwiAction::Stop,
                        ]);
                        Answer::Twi(0, action, value & 1 != 0, value)
                    }
                };
                give(avr, answer);
            }
            17 => self.analog(avr),
            18..24 => {
                let register = self.random.pick(self.registers);
                let value = self.random.value();
                avr.write_data(register, value);
            }
            24..28 => {
                let register = self.random.pick(self.registers);
                avr.read_data(register);
            }
            28..31 => {
                let sreg = avr.cpu.sreg() | 0x80;
                avr.write_data(0x5f, sreg);
            }
            31 | 32 => {
                // Now and then long enough for the watchdog.
                let most = self.random.pick(&[64, 4096, 4096, 4096, 200_000]);
                let jump = self.random.below(most);
                avr.cpu.cycles += jump;
                self.jumped += jump;
            }
            // The next step of a two-wire transfer of an ATmega328P: TWDR, then TWCR.
            36 | 37 if self.registers.contains(&0xbc) => {
                avr.write_data(0xbb, self.random.byte());
                self.hear(avr, |_| {});
                avr.write_data(0xbc, self.random.pick(&[0x84, 0x94, 0xa4, 0xc4, 0xc5]));
            }
            // Many events of the host's own.
            33 => {
                let cycles = self.random.pick(&[1, 100, 1 << 20, u64::MAX]);
                for i in 0..self.random.below(200) {
                    avr.cpu.add_event(Event::Host(i as u32 & 7), cycles);
                }
            }
            34 => {
                let id = self.random.below(8) as u32;
                let cycles = self.random.below(1000);
                if self.random.one_in(2) {
                    avr.cpu.update_event(Event::Host(id), cycles);
                } else {
                    avr.cpu.clear_event(Event::Host(id));
                }
            }
            35 => avr.cpu.pc = self.random.next() as u32,
            _ => {}
        }
        self.hear(avr, |_| {});
    }
}
