// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The simulation engine of EON Prova, an electronics simulator (plan madde 51).
//!
//! It is a library with no window. Simulated time is counted by the engine and never read from the
//! computer, so the same input gives the same output. How it works: `docs/architecture.md`.
//!
//! This crate joins the others: a [`Circuit`] of boards with their programs becomes a [`Simulation`].
//!
//! ```
//! use eon_prova_engine::firmware::{read, Format, Limits, Target};
//! use eon_prova_engine::{Circuit, PartLibrary, PartSpec, PinRef, Simulation};
//! use eon_prova_engine::{Options, SimTime, Span, Work};
//!
//! // What a compiler gives: pin 13 becomes an output and is switched for ever.
//! let hex = b":0800000000E204B91D9AFECFD5\n:00000001FF\n";
//! let program = read(hex, Format::IntelHex, Target::Avr, Limits::default()).unwrap();
//! let circuit = Circuit {
//!     parts: vec![PartSpec::new("uno", "arduino-uno-r3")],
//!     programs: vec![("uno".into(), program)],
//!     ..Circuit::default()
//! };
//! let made = Simulation::new(&circuit, &PartLibrary::standard(), &Options::default());
//! let (mut simulation, _notices) = made.unwrap();
//! let led = simulation.probe(&PinRef::new("uno", "13"), 1000).unwrap();
//! simulation.run_until(SimTime::ZERO.after(Span::from_us(1)), Work::new(u64::MAX));
//! let mut edges = Vec::new();
//! simulation.edges(led, 0, &mut edges);
//! // Two cycles of 62.5 ns to set it up, and then four for each turn of the loop.
//! let times: Vec<u64> = edges.iter().map(|edge| edge.at.ps()).collect();
//! assert_eq!(times, [125_000, 375_000, 625_000, 875_000]);
//! ```

mod atmega328p;
mod circuit;
mod library;
mod meters;
mod noise;
mod parts;
mod simulation;
mod uart;
mod uno;

/// Reading the files that a compiler makes.
pub use eon_prova_firmware as firmware;
/// Nets, chips and parts: what a new part type is made of.
pub use eon_prova_kernel as kernel;

pub use circuit::{AttrValue, Circuit, LoadError, Notice, PartSpec, ProgramProblem};
pub use eon_prova_kernel::{
    ControlValue, Diagnostic, Edge, ElementReading, Fault, Figures, FrameMark, Held, InputError,
    InputEvent, Level, Limits, MeterError, MeterReading, NetIx, Options, PartIx, Periods, PinRef,
    ProbeError, ProbeId, Raised, Rhythm, RunStatus, SerialByte, Severity, Slice, TraceMode, Work,
};
pub use eon_prova_time::{Clock, Freq, SimTime, Span};
pub use library::{Build, Builder, PartLibrary};
pub use meters::{Metered, Power};
pub use parts::{
    describe, limits, model_card, parts, Limit, ModelCard, Part, Pins, Property, Validation, View,
    What,
};
pub use simulation::{Control, PinReading, Simulation, StreamId};
