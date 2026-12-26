// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Static circuits: resistors, switches, junctions (diode, LED, Zener) and sources. Such a circuit has
//! exactly one solution. [`solve`] finds it as a pure function of the circuit: the same circuit gives the
//! same bits on every machine, whatever was solved before and in whatever order its elements are listed.
//! Equations and rules: docs/architecture.md, sections 2.2, 3.1, 3.3 and 3.4.

mod circuit;
mod lu;
mod newton;

pub use circuit::{
    Circuit, CircuitError, Element, Junction, Limits, Node, LEAST_OHMS, MOST_OHMS, MOST_VOLTS,
};
pub use newton::{solve, Held, Solution, Unsolved, THERMAL_VOLTS};
