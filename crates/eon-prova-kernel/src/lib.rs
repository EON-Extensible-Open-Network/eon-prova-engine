// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The event kernel of EON Prova (docs/architecture.md, sections 1.2, 2, 4, 5 and 7).
//!
//! It joins chips and parts by nets and decides who acts when. It knows no chip and no part: those come
//! from outside as [`Core`] and [`Behaviour`]. It reads no clock, file or socket and has no threads, and
//! the order in which parts and wires are given means nothing.

mod chip;
mod diagnostic;
mod group;
mod island;
mod kernel;
mod load;
mod log;
mod meter;
mod net;
mod part;
mod queue;

pub use chip::{Core, CoreFault, CoreOutput, PinIx, Stop, Work};
pub use diagnostic::{Contract, Diagnostic, Fault, Raised, Severity};
pub use eon_prova_analog::{Held, Junction};
pub use island::{Conductor, ElementSpec, Heat};
pub use kernel::{
    ControlValue, Edge, ElementReading, FrameMark, InputError, InputEvent, Kernel, Limits, NetIx,
    NetReading, Options, PartIx, ProbeError, ProbeId, RunStatus, SerialByte,
};
pub use load::{BaudLink, LoadError, Netlist, PartSpec, PinRef, PinRole, PinSpec};
pub use log::TraceMode;
pub use meter::{Figures, MeterError, MeterReading, MeterSpec, Periods, Rhythm, Slice};
pub use net::{Drive, Level, Of, Sense, Source};
pub use part::{Behaviour, Causes, Ctx, ViewValue, ViewWriter, MAX_CONTROLS, MAX_PINS, MAX_TIMERS};
pub use queue::Delay;
