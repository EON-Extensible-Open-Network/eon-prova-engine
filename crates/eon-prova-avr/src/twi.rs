// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! The two-wire interface (I²C), as a master.

use crate::cpu::{Cpu, Event};
use crate::interrupt::Interrupt;
use crate::output::Signal;

#[derive(Clone, Copy, Debug)]
pub struct TwiConfig {
    pub interrupt: u8,
    pub twbr: u16,
    pub twcr: u16,
    pub twsr: u16,
    pub twdr: u16,
}

/// The one of an `ATmega328P`.
pub const TWI: TwiConfig = TwiConfig {
    interrupt: 0x30,
    twbr: 0xb8,
    twsr: 0xb9,
    twdr: 0xbb,
    twcr: 0xbc,
};

const TWINT: u8 = 0x80; // TWCR, like the following ones
const TWEA: u8 = 0x40;
const TWSTA: u8 = 0x20;
const TWSTO: u8 = 0x10;
const TWEN: u8 = 0x04;
const TWIE: u8 = 0x01;
const TWPS: u8 = 0x03; // TWSR: prescaler
const TWS: u8 = 0xf8; // TWSR: status, one of the following ones

const IDLE: u8 = 0xf8;
const START: u8 = 0x08;
const REPEATED_START: u8 = 0x10;
const SLAW_ACK: u8 = 0x18;
const SLAW_NACK: u8 = 0x20;
const DATA_SENT_ACK: u8 = 0x28;
const DATA_SENT_NACK: u8 = 0x30;
const SLAR_ACK: u8 = 0x40;
const SLAR_NACK: u8 = 0x48;
const DATA_RECEIVED_ACK: u8 = 0x50;
const DATA_RECEIVED_NACK: u8 = 0x58;

/// What the master does on the bus. Each is answered with the method of [`Twi`] named here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TwiAction {
    /// [`Twi::complete_start`].
    Start { repeated: bool },
    /// [`Twi::complete_connect`].
    Connect { address: u8, write: bool },
    /// [`Twi::complete_write`].
    Write { value: u8 },
    /// [`Twi::complete_read`]. `ack`: the master wants more bytes after this one.
    Read { ack: bool },
    /// [`Twi::complete_stop`].
    Stop,
}

#[derive(Clone, Debug)]
pub struct Twi {
    config: TwiConfig,
    index: u8,
    busy: bool,
    /// Somebody outside answers [`Signal::Twi`]. Otherwise it is as if the bus were empty: every action is
    /// over at once and nobody acknowledges.
    pub attached: bool,
}

impl Twi {
    pub(crate) fn new(config: TwiConfig, index: u8, cpu: &mut Cpu) -> Twi {
        let twi = Twi {
            config,
            index,
            busy: false,
            attached: false,
        };
        twi.update_status(cpu, IDLE);
        twi
    }

    pub fn config(&self) -> &TwiConfig {
        &self.config
    }

    fn interrupt(&self) -> Interrupt {
        let register = self.config.twcr;
        Interrupt::new(self.config.interrupt, (register, TWINT), (register, TWIE))
    }

    fn status(&self, cpu: &Cpu) -> u8 {
        cpu.data[usize::from(self.config.twsr)] & TWS
    }

    fn update_status(&self, cpu: &mut Cpu, status: u8) {
        let register = &mut cpu.data[usize::from(self.config.twsr)];
        *register = *register & !TWS | status;
        cpu.set_interrupt_flag(self.interrupt());
    }

    /// TWCR.
    pub(crate) fn write(&mut self, cpu: &mut Cpu, value: u8) {
        let register = usize::from(self.config.twcr);
        cpu.data[register] = value;
        cpu.clear_interrupt_by_flag(self.interrupt(), value);
        cpu.update_interrupt_enable(self.interrupt(), value);
        if value & TWINT != 0 && value & TWEN != 0 && !self.busy {
            let event = Event::Twi {
                twi: self.index,
                control: value,
                status: self.status(cpu),
                data: cpu.data[usize::from(self.config.twdr)],
            };
            cpu.add_event(event, 0);
        } else {
            cpu.data[register] = value;
        }
    }

    /// Begins what a write to TWCR has asked for, with the registers as they were then. True if somebody
    /// has to answer.
    pub(crate) fn begin(&mut self, cpu: &mut Cpu, control: u8, status: u8, data: u8) -> bool {
        let action = if control & TWSTA != 0 {
            TwiAction::Start {
                repeated: status != IDLE,
            }
        } else if control & TWSTO != 0 {
            TwiAction::Stop
        } else {
            match status {
                START | REPEATED_START => TwiAction::Connect {
                    address: data >> 1,
                    write: data & 1 == 0,
                },
                SLAW_ACK | DATA_SENT_ACK => TwiAction::Write { value: data },
                SLAR_ACK | DATA_RECEIVED_ACK => TwiAction::Read {
                    ack: control & TWEA != 0,
                },
                _ => return false,
            }
        };
        self.busy = true;
        cpu.emit(Signal::Twi {
            twi: self.index,
            action,
        });
        if !self.attached {
            match action {
                TwiAction::Start { .. } => self.complete_start(cpu),
                TwiAction::Connect { .. } => self.complete_connect(cpu, false),
                TwiAction::Write { .. } => self.complete_write(cpu, false),
                TwiAction::Read { .. } => self.complete_read(cpu, 0xff),
                TwiAction::Stop => self.complete_stop(cpu),
            }
        }
        self.attached
    }

    // Answers

    pub fn complete_start(&mut self, cpu: &mut Cpu) {
        self.busy = false;
        let first = self.status(cpu) == IDLE;
        self.update_status(cpu, if first { START } else { REPEATED_START });
    }

    pub fn complete_stop(&mut self, cpu: &mut Cpu) {
        self.busy = false;
        cpu.clear_bits(self.config.twcr, TWSTO);
        self.update_status(cpu, IDLE);
    }

    pub fn complete_connect(&mut self, cpu: &mut Cpu, ack: bool) {
        self.busy = false;
        let read = cpu.data[usize::from(self.config.twdr)] & 1 != 0;
        let status = match (read, ack) {
            (true, true) => SLAR_ACK,
            (true, false) => SLAR_NACK,
            (false, true) => SLAW_ACK,
            (false, false) => SLAW_NACK,
        };
        self.update_status(cpu, status);
    }

    pub fn complete_write(&mut self, cpu: &mut Cpu, ack: bool) {
        self.busy = false;
        self.update_status(cpu, if ack { DATA_SENT_ACK } else { DATA_SENT_NACK });
    }

    pub fn complete_read(&mut self, cpu: &mut Cpu, value: u8) {
        self.busy = false;
        let ack = cpu.data[usize::from(self.config.twcr)] & TWEA != 0;
        cpu.data[usize::from(self.config.twdr)] = value;
        let status = if ack {
            DATA_RECEIVED_ACK
        } else {
            DATA_RECEIVED_NACK
        };
        self.update_status(cpu, status);
    }

    /// Clock cycles per bit. The frequency of SCL is the clock frequency divided by it.
    pub fn clock_divider(&self, cpu: &Cpu) -> u32 {
        let prescaler = 1 << (2 * (cpu.data[usize::from(self.config.twsr)] & TWPS));
        16 + 2 * u32::from(cpu.data[usize::from(self.config.twbr)]) * prescaler
    }
}
