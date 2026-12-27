// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What the kernel asks of a chip (docs/architecture.md, sections 4.1 and 4.2).

use crate::{Diagnostic, Drive, Level, PinSpec};
use eon_prova_time::{SimTime, Span};

/// A chip with one time front: a microcontroller with its timers, or several processors whose inner order
/// is the chip's own business.
///
/// Everything it does is an *action* that is atomic at its start. An action sees every change of a net
/// before its start and none at the same instant, and what it puts out is stamped at its start or later.
/// The kernel stops a chip that breaks one of the rules below with [`crate::Fault::Contract`], because
/// from then on the order of events would be wrong.
///
/// All of its state is plain data.
pub trait Core: Send {
    /// The same list every time. A [`PinIx`] counts in it.
    fn pins(&self) -> &[PinSpec];

    /// When the next action starts. [`SimTime::NEVER`]: only an input can wake it.
    fn next_at(&self) -> SimTime;

    /// Does, in order, all actions that start at `limit` or before, and returns right after one that puts
    /// something into `out`. An action costs at least one unit of `work`; without any left it returns
    /// [`Stop::Budget`], which must not change what it does later. After [`Stop::Limit`] the next action
    /// is later than `limit`. After [`Stop::Fault`] [`Core::next_at`] is the time of the fault.
    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop;

    /// All pins whose level changes at `at`, at once and in the order of the pins; each has its new level
    /// from `at` on. The next action is always later than `at`, before the call and after it. A change that
    /// the chip has made itself is reported as well.
    fn input(&mut self, at: SimTime, pins: &[(PinIx, Level)]);

    /// The answer to [`CoreOutput::Sample`], before a [`Core::input`] of the same instant: the volts of the pin
    /// above the ground pin of the chip just before `at`. `None`: nothing holds its net. As for `input`, the
    /// next action is later than `at`.
    fn sampled(&mut self, _at: SimTime, _ticket: u16, _volts: Option<f64>) {}

    /// The voltage between the supply and the ground pin; 0 without a supply. Called once before anything
    /// else; a later version of the kernel will call it on every change.
    fn supply(&mut self, _at: SimTime, _volts: f64) {}

    /// `None`: this chip cannot be copied, and then neither can a simulation with it.
    fn boxed_clone(&self) -> Option<Box<dyn Core>>;
}

/// The number of a pin in [`Core::pins`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinIx(pub u16);

/// What an action does to the world.
#[derive(Clone, Debug, PartialEq)]
pub enum CoreOutput {
    /// From `at` on the pin does this. Changes of one pin that are still to come are all kept; a second
    /// one at the same instant replaces the first.
    Drive {
        at: SimTime,
        pin: PinIx,
        drive: Drive,
    },
    /// Asks for the voltage of the pin at `at`; [`Core::sampled`] brings it, with the same `ticket`. A second
    /// one with this time and ticket replaces the first.
    Sample {
        at: SimTime,
        pin: PinIx,
        ticket: u16,
    },
    /// The length of a bit of this serial port, for a serial monitor that is set to "auto"
    /// ([`crate::BaudLink`]) and for nothing else.
    Baud {
        at: SimTime,
        uart: u8,
        bit: Span,
    },
    Note {
        at: SimTime,
        what: Diagnostic,
    },
}

/// Why [`Core::run`] has returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Everything up to the limit is done.
    Limit,
    /// The last action has put something out.
    Output,
    /// There is no work left.
    Budget,
    /// Somebody wants to look at the chip here. The next call goes on.
    Breakpoint,
    /// It cannot go on.
    Fault(CoreFault),
}

/// Why a chip cannot go on: a stable code, never a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreFault(pub &'static str);

/// How much may still be done before the host gets control back: instructions, events and solver steps.
/// It counts what is simulated and not what the computer needs for it, so it is the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work(u64);

impl Work {
    pub const fn new(units: u64) -> Work {
        Work(units)
    }

    pub const fn left(self) -> u64 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Takes more than is left if it must: what has begun is finished.
    #[inline]
    pub const fn take(&mut self, units: u64) {
        self.0 = self.0.saturating_sub(units);
    }
}
