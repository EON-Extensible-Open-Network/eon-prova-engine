// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! The serial port. Whole bytes go in and out; each takes as long as its bits would.

use crate::cpu::{Cpu, Event};
use crate::interrupt::{Interrupt, Sticky};
use crate::output::Signal;

#[derive(Clone, Copy, Debug)]
pub struct UsartConfig {
    pub rx_complete_interrupt: u8,
    pub data_register_empty_interrupt: u8,
    pub tx_complete_interrupt: u8,
    pub ucsra: u16,
    pub ucsrb: u16,
    pub ucsrc: u16,
    pub ubrrl: u16,
    pub ubrrh: u16,
    pub udr: u16,
}

/// The one of an `ATmega328P`.
pub const USART_0: UsartConfig = UsartConfig {
    rx_complete_interrupt: 0x24,
    data_register_empty_interrupt: 0x26,
    tx_complete_interrupt: 0x28,
    ucsra: 0xc0,
    ucsrb: 0xc1,
    ucsrc: 0xc2,
    ubrrl: 0xc4,
    ubrrh: 0xc5,
    udr: 0xc6,
};

const RXC: u8 = 0x80; // UCSRA: receive complete
const TXC: u8 = 0x40; // UCSRA: transmit complete
const UDRE: u8 = 0x20; // UCSRA: data register empty
const FE: u8 = 0x10; // UCSRA: the stop bit of the byte in UDR was no stop bit
const DOR: u8 = 0x08; // UCSRA: bytes were lost before the one in UDR
const UPE: u8 = 0x04; // UCSRA: the parity of the byte in UDR is wrong
const U2X: u8 = 0x02; // UCSRA: double speed
const MPCM: u8 = 0x01; // UCSRA: multi-processor mode
const RXCIE: u8 = 0x80; // UCSRB: interrupt enable bits
const TXCIE: u8 = 0x40;
const UDRIE: u8 = 0x20;
const RXEN: u8 = 0x10; // UCSRB: receiver enable
const TXEN: u8 = 0x08; // UCSRB: transmitter enable
const RXB8: u8 = 0x02; // UCSRB: the ninth bit that came in
const UCSZ2: u8 = 0x04; // UCSRB: character size
const TXB8: u8 = 0x01; // UCSRB: the ninth bit to send
const UPM1: u8 = 0x20; // UCSRC: parity on
const UPM0: u8 = 0x10; // UCSRC: parity odd
const USBS: u8 = 0x08; // UCSRC: two stop bits
const UCSZ10: u8 = 0x06; // UCSRC: character size

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsartRegister {
    ControlA,
    ControlB,
    ControlC,
    Baud,
    Data,
}

/// What a receiver that looks at the pin bit by bit has seen ([`crate::Avr::arrive`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrived {
    /// Up to nine bits.
    pub value: u16,
    /// Where the stop bit should be, the line was low.
    pub framing_error: bool,
    pub parity_error: bool,
}

/// A byte that has come in, with what UCSRA and UCSRB say about it when its turn comes.
#[derive(Clone, Copy, Debug, Default)]
struct Received {
    value: u8,
    /// FE, DOR and UPE.
    status: u8,
    /// Only a receiver that has looked at the pin knows of one.
    ninth: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Usart {
    config: UsartConfig,
    index: u8,
    rx_busy: bool,
    /// The cycle in which the frame in the shift register is out; none while that is empty.
    tx_end: Option<u64>,
    /// The byte in UDR behind it, with TXB8 as it was at the write. UDRE is clear while there is one.
    tx_buffer: Option<(u8, bool)>,
    tx_ninth: bool,
    /// The receive buffer of two, the oldest first; `waiting` of them are unread.
    buffer: [Received; 2],
    waiting: u8,
    /// A third byte, that stays in the shift register while the buffer is full.
    held: Option<Received>,
    /// A byte has been lost, and the next one is to say so.
    overrun: bool,
    /// FE and UPE as they are shown. avr8js never sets them. What a program puts there past the hooks stays as it is.
    rx_errors: u8,
}

impl Usart {
    pub(crate) fn new(config: UsartConfig, index: u8, cpu: &mut Cpu) -> Usart {
        cpu.data[usize::from(config.ucsra)] = UDRE;
        cpu.data[usize::from(config.ucsrb)] = 0;
        cpu.data[usize::from(config.ucsrc)] = UCSZ10; // 8 bits
        Usart {
            config,
            index,
            rx_busy: false,
            tx_end: None,
            tx_buffer: None,
            tx_ninth: false,
            buffer: [Received::default(); 2],
            waiting: 0,
            held: None,
            overrun: false,
            rx_errors: 0,
        }
    }

    pub fn config(&self) -> &UsartConfig {
        &self.config
    }

    fn interrupt(&self, address: u8, flag: u8, enable: u8) -> Interrupt {
        Interrupt::new(
            address,
            (self.config.ucsra, flag),
            (self.config.ucsrb, enable),
        )
    }

    /// Stays pending until the byte is read.
    fn rx_complete(&self) -> Interrupt {
        self.interrupt(self.config.rx_complete_interrupt, RXC, RXCIE)
            .sticky(Sticky::Yes)
    }

    /// A level: serving it leaves UDRE, so it comes again until UDR is written or UDRIE is cleared.
    fn data_register_empty(&self) -> Interrupt {
        self.interrupt(self.config.data_register_empty_interrupt, UDRE, UDRIE)
            .sticky(Sticky::Yes)
    }

    fn tx_complete(&self) -> Interrupt {
        self.interrupt(self.config.tx_complete_interrupt, TXC, TXCIE)
    }

    pub(crate) fn write(
        &mut self,
        cpu: &mut Cpu,
        (register, address): (UsartRegister, u16),
        value: u8,
    ) {
        let old = cpu.data[usize::from(address)];
        let changed = value ^ old;
        let reconfigured = match register {
            UsartRegister::ControlA => {
                // The flags stay; only TXC is cleared, by a one (below).
                cpu.data[usize::from(address)] = old & !(MPCM | U2X) | value & (MPCM | U2X);
                cpu.clear_interrupt_by_flag(self.tx_complete(), value);
                changed & U2X != 0
            }
            UsartRegister::ControlB => {
                cpu.update_interrupt_enable(self.rx_complete(), value);
                cpu.update_interrupt_enable(self.data_register_empty(), value);
                cpu.update_interrupt_enable(self.tx_complete(), value);
                if old & RXEN != 0 && value & RXEN == 0 {
                    self.flush(cpu);
                }
                cpu.data[usize::from(address)] = value;
                changed & (UCSZ2 | RXEN | TXEN) != 0
            }
            UsartRegister::ControlC | UsartRegister::Baud => {
                cpu.data[usize::from(address)] = value;
                true
            }
            UsartRegister::Data => {
                self.send(cpu, value);
                cpu.data[usize::from(address)] = value;
                false
            }
        };
        if reconfigured {
            cpu.emit(Signal::SerialConfig { usart: self.index });
        }
    }

    /// A write to UDR. Nothing takes it while the transmitter is off or a byte already waits.
    fn send(&mut self, cpu: &mut Cpu, value: u8) {
        if !self.tx_enabled(cpu) || self.tx_buffer.is_some() {
            return;
        }
        let ninth = cpu.data[usize::from(self.config.ucsrb)] & TXB8 != 0;
        if self.tx_end.is_some() {
            self.tx_buffer = Some((value, ninth));
            cpu.clear_interrupt(self.data_register_empty(), true);
        } else {
            self.load(cpu, (value, ninth), cpu.cycles);
        }
        cpu.clear_interrupt(self.tx_complete(), true);
    }

    /// A byte goes into the shift register, at the cycle `start`.
    fn load(&mut self, cpu: &mut Cpu, (value, ninth): (u8, bool), start: u64) {
        let end = start.saturating_add(self.char_cycles(cpu));
        self.tx_end = Some(end);
        self.tx_ninth = ninth;
        cpu.emit(Signal::SerialSent {
            usart: self.index,
            value,
        });
        let cycles = end.saturating_sub(cpu.cycles);
        cpu.add_event(Event::UsartSent(self.index), cycles);
    }

    /// The frame is out. The byte that waits follows without a pause; what was written is finished even if
    /// the transmitter has been switched off since.
    pub(crate) fn sent(&mut self, cpu: &mut Cpu) {
        let end = self.tx_end.take().unwrap_or(cpu.cycles);
        if let Some(next) = self.tx_buffer.take() {
            self.load(cpu, next, end);
            cpu.set_interrupt_flag(self.data_register_empty());
        } else {
            cpu.set_interrupt_flag(self.tx_complete());
        }
    }

    /// A reset of the chip: nothing waits to be sent or read. The frame on its way is left to end.
    pub(crate) fn reset(&mut self, cpu: &mut Cpu) {
        self.tx_buffer = None;
        cpu.set_bits(self.config.ucsra, UDRE);
        self.flush(cpu);
    }

    /// The ninth bit of the byte that [`Signal::SerialSent`] has last told of.
    pub fn sending_ninth(&self) -> bool {
        self.tx_ninth
    }

    /// Reading UDR: the oldest byte, or 0 when there is none.
    pub(crate) fn read_data(&mut self, cpu: &mut Cpu) -> u8 {
        let mask = 0xff >> 8_u8.saturating_sub(self.bits_per_char(cpu));
        let mut value = 0;
        if self.waiting > 0 {
            value = self.buffer[0].value & mask;
            self.buffer[0] = self.buffer[1];
            self.waiting -= 1;
            if let Some(held) = self.held.take() {
                self.put(held);
            }
        }
        self.show(cpu);
        value
    }

    /// The receiver is switched off: what waits to be read is gone.
    fn flush(&mut self, cpu: &mut Cpu) {
        self.waiting = 0;
        self.held = None;
        self.overrun = false;
        self.show(cpu);
    }

    /// Into the buffer, or to wait in the shift register for a place there.
    fn put(&mut self, byte: Received) {
        match self.buffer.get_mut(usize::from(self.waiting)) {
            Some(place) => {
                *place = byte;
                self.waiting += 1;
            }
            None => self.held = Some(byte),
        }
    }

    /// UCSRA and RXB8 tell of the byte that UDR gives next. Without one there is no RXC.
    fn show(&mut self, cpu: &mut Cpu) {
        // DOR is read only: whatever got there past the hooks, the next look puts it right.
        let status = if self.waiting == 0 {
            0
        } else {
            self.buffer[0].status
        };
        let shown = &mut cpu.data[usize::from(self.config.ucsra)];
        *shown = *shown & !DOR | status & DOR;
        self.set_errors(cpu, status & !DOR);
        if self.waiting == 0 {
            cpu.clear_interrupt(self.rx_complete(), true);
            return;
        }
        let next = self.buffer[0];
        if let Some(ninth) = next.ninth.filter(|_| self.bits_per_char(cpu) == 9) {
            let control = &mut cpu.data[usize::from(self.config.ucsrb)];
            *control = *control & !RXB8 | if ninth { RXB8 } else { 0 };
        }
    }

    /// A start bit. A byte that still waits in the shift register is written over.
    pub(crate) fn start(&mut self) {
        if self.held.take().is_some() {
            self.overrun = true;
        }
    }

    fn set_errors(&mut self, cpu: &mut Cpu, errors: u8) {
        if self.rx_errors | errors != 0 {
            let status = &mut cpu.data[usize::from(self.config.ucsra)];
            *status = *status & !self.rx_errors | errors;
            self.rx_errors = errors;
        }
    }

    pub(crate) fn arrived(&mut self, cpu: &mut Cpu, arrived: Arrived) {
        if !self.rx_enabled(cpu) {
            return;
        }
        let error = |wrong, flag| if wrong { flag } else { 0 };
        self.start();
        self.complete(
            cpu,
            Received {
                value: arrived.value as u8,
                status: error(arrived.framing_error, FE) | error(arrived.parity_error, UPE),
                ninth: Some(arrived.value & 0x100 != 0),
            },
        );
    }

    /// A byte begins to arrive. False when the receiver is off or still busy with the last one.
    pub fn receive(&mut self, cpu: &mut Cpu, value: u8) -> bool {
        if self.rx_busy || !self.rx_enabled(cpu) {
            return false;
        }
        self.start();
        self.rx_busy = true;
        let usart = self.index;
        cpu.add_event(Event::UsartReceived { usart, value }, self.char_cycles(cpu));
        true
    }

    pub(crate) fn received(&mut self, cpu: &mut Cpu, value: u8) {
        self.rx_busy = false;
        if !self.rx_enabled(cpu) {
            return;
        }
        let byte = Received {
            value,
            ..Received::default()
        };
        self.complete(cpu, byte);
    }

    fn complete(&mut self, cpu: &mut Cpu, mut byte: Received) {
        if std::mem::take(&mut self.overrun) {
            byte.status |= DOR;
        }
        self.put(byte);
        self.show(cpu);
        cpu.set_interrupt_flag(self.rx_complete());
        cpu.emit(Signal::SerialReceived {
            usart: self.index,
            value: byte.value,
        });
    }

    // What the registers say

    pub fn rx_busy(&self) -> bool {
        self.rx_busy
    }

    pub fn rx_enabled(&self, cpu: &Cpu) -> bool {
        cpu.data[usize::from(self.config.ucsrb)] & RXEN != 0
    }

    pub fn tx_enabled(&self, cpu: &Cpu) -> bool {
        cpu.data[usize::from(self.config.ucsrb)] & TXEN != 0
    }

    pub fn bits_per_char(&self, cpu: &Cpu) -> u8 {
        if cpu.data[usize::from(self.config.ucsrb)] & UCSZ2 != 0 {
            9 // 4 to 6 are reserved
        } else {
            5 + (cpu.data[usize::from(self.config.ucsrc)] & UCSZ10) / 2
        }
    }

    pub fn stop_bits(&self, cpu: &Cpu) -> u8 {
        1 + u8::from(cpu.data[usize::from(self.config.ucsrc)] & USBS != 0)
    }

    pub fn parity_enabled(&self, cpu: &Cpu) -> bool {
        cpu.data[usize::from(self.config.ucsrc)] & UPM1 != 0
    }

    pub fn parity_odd(&self, cpu: &Cpu) -> bool {
        cpu.data[usize::from(self.config.ucsrc)] & UPM0 != 0
    }

    /// Clock cycles per bit. The baud rate is the clock frequency divided by it.
    pub fn bit_cycles(&self, cpu: &Cpu) -> u32 {
        let ubrr = u16::from_be_bytes([
            cpu.data[usize::from(self.config.ubrrh)],
            cpu.data[usize::from(self.config.ubrrl)],
        ]);
        let double = cpu.data[usize::from(self.config.ucsra)] & U2X != 0;
        (u32::from(ubrr) + 1) * if double { 8 } else { 16 }
    }

    /// Clock cycles for a start bit, the data, parity and stop bits.
    pub fn char_cycles(&self, cpu: &Cpu) -> u64 {
        let bits =
            1 + self.bits_per_char(cpu) + self.stop_bits(cpu) + u8::from(self.parity_enabled(cpu));
        u64::from(self.bit_cycles(cpu)) * u64::from(bits)
    }
}
