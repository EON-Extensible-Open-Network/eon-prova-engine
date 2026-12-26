// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The bits of a serial frame, one after the other. When each of them comes is the business of the user of
//! this module: a chip counts in clock cycles, the serial bridge of a board in picoseconds.

use eon_prova_kernel::Level;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Parity {
    None,
    Even,
    Odd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    /// 5 to 9.
    pub data_bits: u8,
    pub parity: Parity,
    /// 1 or 2.
    pub stop_bits: u8,
}

impl Format {
    pub const EIGHT_N_ONE: Format = Format {
        data_bits: 8,
        parity: Parity::None,
        stop_bits: 1,
    };

    /// The start bit, the data and the parity.
    fn before_stop(self) -> u8 {
        1 + self.data_bits + u8::from(self.parity != Parity::None)
    }

    /// The bit that makes the number of ones even or odd.
    fn parity_of(self, value: u16) -> u16 {
        value.count_ones() as u16 & 1 ^ u16::from(self.parity == Parity::Odd)
    }
}

/// Shifts out a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sender {
    bits: u16,
    left: u8,
}

impl Sender {
    pub fn new(format: Format, value: u16) -> Sender {
        let data = value & ((1 << format.data_bits) - 1);
        let mut bits = data << 1;
        if format.parity != Parity::None {
            bits |= format.parity_of(data) << (1 + format.data_bits);
        }
        let before_stop = format.before_stop();
        Sender {
            bits: bits | u16::MAX << before_stop,
            left: before_stop + format.stop_bits,
        }
    }

    /// The level for the time of one more bit; `None` after the last stop bit.
    pub fn next(&mut self) -> Option<Level> {
        self.left = self.left.checked_sub(1)?;
        let level = Level::from(self.bits & 1 != 0);
        self.bits >>= 1;
        Some(level)
    }
}

/// Takes the level in the middle of each bit, from the start bit on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Receiver {
    format: Format,
    bits: u16,
    seen: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    pub value: u16,
    /// Where the first stop bit should be, the line was low.
    pub framing_error: bool,
    pub parity_error: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Look again after the time of a bit.
    More,
    /// It was only a spike and no start bit.
    Nothing,
    /// A second stop bit is not looked at.
    Frame(Frame),
}

impl Receiver {
    pub fn new(format: Format) -> Receiver {
        Receiver {
            format,
            bits: 0,
            seen: 0,
        }
    }

    pub fn hear(&mut self, level: Level) -> Heard {
        let one = u16::from(level.is_high());
        if self.seen == 0 && one != 0 {
            return Heard::Nothing;
        }
        if self.seen < self.format.before_stop() {
            self.bits |= one << self.seen;
            self.seen += 1;
            return Heard::More;
        }
        let value = self.bits >> 1 & ((1 << self.format.data_bits) - 1);
        let parity = self.bits >> (1 + self.format.data_bits);
        Heard::Frame(Frame {
            value,
            framing_error: one == 0,
            parity_error: self.format.parity != Parity::None
                && parity != self.format.parity_of(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(format: Format, value: u16) -> String {
        let mut sender = Sender::new(format, value);
        std::iter::from_fn(|| sender.next())
            .map(|l| if l.is_high() { '1' } else { '0' })
            .collect()
    }

    fn hear(format: Format, levels: &str) -> Heard {
        let mut receiver = Receiver::new(format);
        let (last, first) = levels.as_bytes().split_last().unwrap();
        for &level in first {
            assert_eq!(receiver.hear(Level::from(level == b'1')), Heard::More);
        }
        receiver.hear(Level::from(*last == b'1'))
    }

    #[test]
    fn a_frame_is_as_the_datasheet_draws_it() {
        // start, least bit first, parity, stop
        assert_eq!(levels(Format::EIGHT_N_ONE, 0x41), "0100000101");
        let format = |data_bits, parity, stop_bits| Format {
            data_bits,
            parity,
            stop_bits,
        };
        assert_eq!(levels(format(7, Parity::Even, 1), 0x43), "0110000111");
        assert_eq!(levels(format(7, Parity::Odd, 2), 0x43), "01100001011");
        assert_eq!(levels(format(5, Parity::None, 2), 0xff), "01111111");
        assert_eq!(levels(format(9, Parity::Even, 1), 0x101), "010000000101");
    }

    #[test]
    fn what_was_sent_is_heard() {
        for data_bits in 5..=9 {
            for parity in [Parity::None, Parity::Even, Parity::Odd] {
                let format = Format {
                    data_bits,
                    parity,
                    stop_bits: 1,
                };
                for value in 0..1 << data_bits {
                    let frame = Frame {
                        value,
                        ..Frame::default()
                    };
                    assert_eq!(hear(format, &levels(format, value)), Heard::Frame(frame));
                }
            }
        }
    }

    #[test]
    fn errors_are_seen() {
        let even = Format {
            parity: Parity::Even,
            ..Format::EIGHT_N_ONE
        };
        let frame = |levels| match hear(even, levels) {
            Heard::Frame(f) => (f.value, f.framing_error, f.parity_error),
            other => panic!("{other:?}"),
        };
        assert_eq!(frame("01000001001"), (0x41, false, false));
        assert_eq!(frame("01000001011"), (0x41, false, true));
        assert_eq!(frame("01000001000"), (0x41, true, false));
        assert_eq!(hear(even, "1"), Heard::Nothing);
    }
}
