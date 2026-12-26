// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a person should know (docs/architecture.md, section 10). Codes and numbers, never sentences.

use crate::PartIx;
use eon_prova_time::SimTime;

/// Something a person should see; the simulation goes on.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    /// Stable. The window has the text for it.
    pub code: &'static str,
    pub severity: Severity,
    /// Pins of the part that raises it.
    pub pins: Vec<u16>,
    /// In SI units; the code says which.
    pub values: Vec<f64>,
}

impl Diagnostic {
    /// A part reacts more than 10^7 times per simulated second to `pins`: a loop of gates, most likely.
    /// Value: the frequency in hertz, if one of the pins is the cause.
    pub const FAST_OSCILLATION: &'static str = "FastOscillation";
    /// Nothing gives this pin a voltage although other parts are connected to it. Seen when views close,
    /// so not while a program has yet to set up its pins.
    pub const FLOATING_INPUT: &'static str = "FloatingInput";
    /// The supply or the ground pin has no voltage, so nothing in the part works.
    pub const NOT_POWERED: &'static str = "NotPowered";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Error,
}

/// A diagnostic with where and when. The same code about the same pins of a part is raised once.
#[derive(Clone, Debug, PartialEq)]
pub struct Raised {
    pub what: Diagnostic,
    pub part: PartIx,
    /// The first time.
    pub at: SimTime,
    /// How often since.
    pub count: u64,
}

/// Why the simulation cannot go on. Its state stays readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The chip says so, with its code.
    Core(PartIx, &'static str),
    /// The chip has broken a rule of [`crate::Core`]: an error in the program, not in the circuit.
    Contract(PartIx, Contract),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    /// [`crate::Core::next_at`] is earlier than before without an input.
    WentBack,
    /// [`crate::Stop::Limit`] although there is something left to do before the limit.
    StoppedEarly,
    /// An action is planned for the instant of an input or before.
    ActsTooEarly,
    /// An output is stamped before the action that makes it.
    OutputInThePast,
    UnknownPin,
    /// More announced changes of pins than [`crate::Limits::planned_changes`].
    TooManyOutputs,
}
