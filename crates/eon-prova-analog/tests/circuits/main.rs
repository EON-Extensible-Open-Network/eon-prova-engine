// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Circuits with a formula, circuits solved by other programs, and circuits nobody would build.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "these are tests, also outside the test functions"
)]

mod closed;
mod hostile;
mod properties;
mod random;
mod tables;

use eon_prova_analog::{solve, Circuit, Element, Junction, Limits, Node, Solution};
use random::*;

const LED: Junction = Junction {
    saturation: 1e-20,
    emission: 1.8,
    ohms: 2.0,
    breakdown: None,
};

fn solved(nets: u32, elements: Vec<Element>) -> Solution {
    let circuit = Circuit { nets, elements };
    circuit.check(&Limits::default()).unwrap();
    solve(&circuit).unwrap()
}

fn near(is: f64, wanted: f64, part: f64) {
    let off = (is - wanted).abs();
    assert!(off <= part * wanted.abs(), "{is} instead of {wanted}");
}
