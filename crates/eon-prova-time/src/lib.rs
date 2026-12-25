// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Simulated time (docs/architecture.md, section 1).
//!
//! An instant is a whole number of picoseconds since the start of the simulation. Nothing here reads a
//! clock of the computer.

#![no_std]

mod clock;

pub use clock::{Clock, Freq};

use core::fmt;

/// A length of simulated time in picoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span(u64);

impl Span {
    pub const ZERO: Span = Span(0);
    pub const MAX: Span = Span(u64::MAX);

    pub const fn from_ps(ps: u64) -> Span {
        Span(ps)
    }

    /// More than 213 days become [`Span::MAX`], here and below.
    pub const fn from_ns(ns: u64) -> Span {
        Span(ns.saturating_mul(1_000))
    }

    pub const fn from_us(us: u64) -> Span {
        Span(us.saturating_mul(1_000_000))
    }

    pub const fn from_ms(ms: u64) -> Span {
        Span(ms.saturating_mul(1_000_000_000))
    }

    pub const fn from_secs(secs: u64) -> Span {
        Span(secs.saturating_mul(1_000_000_000_000))
    }

    pub const fn ps(self) -> u64 {
        self.0
    }
}

/// An instant: picoseconds since the start of the simulation. The range is 213 days.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimTime(u64);

impl SimTime {
    pub const ZERO: SimTime = SimTime(0);
    /// Later than everything that happens.
    pub const NEVER: SimTime = SimTime(u64::MAX);

    pub const fn from_ps(ps: u64) -> SimTime {
        SimTime(ps)
    }

    pub const fn ps(self) -> u64 {
        self.0
    }

    /// An instant past the end of the range is [`SimTime::NEVER`].
    #[must_use]
    pub const fn after(self, span: Span) -> SimTime {
        SimTime(self.0.saturating_add(span.0))
    }

    /// The time from `earlier` to this instant; zero if `earlier` is in fact later.
    pub const fn since(self, earlier: SimTime) -> Span {
        Span(self.0.saturating_sub(earlier.0))
    }
}

/// Seconds with all twelve decimals, so that nothing is hidden by rounding.
impl fmt::Display for SimTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const SECOND: u64 = 1_000_000_000_000;
        write!(f, "{}.{:012} s", self.0 / SECOND, self.0 % SECOND)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::ToString;

    #[test]
    fn units() {
        assert_eq!(Span::from_ns(1).ps(), 1_000);
        assert_eq!(Span::from_us(1), Span::from_ns(1_000));
        assert_eq!(Span::from_ms(1), Span::from_us(1_000));
        assert_eq!(Span::from_secs(1), Span::from_ms(1_000));
        assert_eq!(Span::from_secs(u64::MAX), Span::MAX);
    }

    #[test]
    fn instants_stop_at_the_end_of_the_range() {
        let t = SimTime::from_ps(u64::MAX - 1);
        assert_eq!(t.after(Span::from_ps(5)), SimTime::NEVER);
        assert_eq!(SimTime::NEVER.after(Span::MAX), SimTime::NEVER);
        assert_eq!(SimTime::ZERO.since(t), Span::ZERO);
        assert_eq!(t.since(SimTime::ZERO).ps(), u64::MAX - 1);
    }

    #[test]
    fn prints_every_picosecond() {
        assert_eq!(
            SimTime::from_ps(1_500_000_000_001).to_string(),
            "1.500000000001 s"
        );
        assert_eq!(SimTime::ZERO.to_string(), "0.000000000000 s");
    }
}
