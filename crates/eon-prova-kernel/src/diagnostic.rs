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
    /// One more pin, if it belongs to another part.
    pub other: Option<(PartIx, u16)>,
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
    /// More current flows through a junction than it stands, as the mean between two view closings: an LED
    /// without a resistor. Values: that mean and the most it stands, in amperes. Looked for until it is
    /// found once.
    pub const LED_OVER_CURRENT: &'static str = "LedOverCurrent";
    /// The same for an element that is no junction, the contact of a button for example. The mean is that of the
    /// size of the current, whatever its direction. Values in amperes.
    pub const PART_OVER_CURRENT: &'static str = "PartOverCurrent";
    /// A resistor becomes hotter than it stands ([`crate::Heat`]). Values: the mean power between two view
    /// closings and the most it stands, in watts. For a piece of a resistor, one side of a wiper, both are those
    /// of the whole one with the current of the piece. Looked for until it is found once.
    pub const PART_OVER_POWER: &'static str = "PartOverPower";
    /// An LED stands against more volts in reverse than it is rated for: it is the wrong way round. Values:
    /// those volts and the most it stands. Looked for when an island is solved.
    pub const REVERSED_PART: &'static str = "ReversedPart";
    /// A pin drives more current than it stands ([`crate::PartSpec::most_amps`]). Values: both, in amperes.
    /// Looked for when an island is solved, and when a pin that is wired straight to a fixed voltage changes.
    pub const PIN_OVER_CURRENT: &'static str = "PinOverCurrent";
    /// Two outputs on one net drive against each other, with more current than one of them stands. `pins` has
    /// the one that gives most and the one that takes most, or the first of the two if the second is in
    /// another part ([`Diagnostic::other`]). Values: what flows from outputs into outputs of this net and what
    /// the weaker of the two stands, in amperes. Looked for like the current of a pin.
    pub const OUTPUT_CONFLICT: &'static str = "OutputConflict";
    /// The program uses the analog converter, which is not simulated yet: it reads 0 V.
    pub const ADC_NOT_SIMULATED: &'static str = "AdcNotSimulated";
    /// The program uses SPI, which is not on the pins yet.
    pub const SPI_NOT_SIMULATED: &'static str = "SpiNotSimulated";
    /// The program uses the two-wire bus, which is not on the pins yet.
    pub const TWI_NOT_SIMULATED: &'static str = "TwiNotSimulated";
    /// The program has executed a word that is no instruction of the chip.
    /// Values: the flash address in bytes, and the word.
    pub const BAD_OPCODE: &'static str = "BadOpcode";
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
    /// No solution was found for the circuit around this part, the first one in it
    /// ([`crate::Kernel::around`] tells the others). A wrong one is never shown.
    SolverFailed(PartIx),
}

impl Fault {
    pub(crate) fn part(self) -> PartIx {
        match self {
            Fault::Core(part, _) | Fault::Contract(part, _) | Fault::SolverFailed(part) => part,
        }
    }

    /// The one of the part that comes first.
    pub(crate) fn min_part(self, other: Fault) -> Fault {
        if other.part() < self.part() {
            other
        } else {
            self
        }
    }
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
