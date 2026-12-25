// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

/// Something the world outside the chip has to know. avr8js calls a function of its host at these
/// moments; here the host reads a list, so a chip is plain data that can be copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// The cycle in which it happened.
    pub at: u64,
    pub signal: Signal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// An [`crate::Event::Host`] is due.
    Host(u32),
    /// A port drives something else: another level, or another direction. Bits of inputs are the PORT
    /// bits, which switch the pull-up resistors.
    Port {
        port: u8,
        value: u8,
        old: u8,
        ddr: u8,
    },
}
