// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What boards do together and to a person, with small programs of our own. That one board does what avr8js
//! does is shown in `tests/avr8js`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "these are tests, also outside the test functions"
)]

mod adc;
mod button;
mod buzzer;
mod conflict;
mod diagnostics;
mod golden;
mod limits;
mod load;
mod meters;
mod parts;
mod potentiometer;
mod programs;
mod rgb_led;
mod same;
mod servo;
mod slide_switch;
mod uart;
mod uno;

use eon_prova_engine::{
    Edge, FrameMark, Level, PinRef, RunStatus, SerialByte, SimTime, Simulation, Work,
};
use golden::{assembled, library, load, unos, us, wire};
use std::collections::BTreeMap;

fn run(simulation: &mut Simulation, end: SimTime) {
    let status = simulation.run_until(end, Work::new(u64::MAX));
    assert_eq!(status, RunStatus::Reached);
}

/// What a part shows now, by the numbers of its views: a level is 0 or 1.
fn views(simulation: &Simulation, part: &str) -> BTreeMap<u8, f64> {
    let part = simulation.part(part).unwrap().0;
    let mut frame = Vec::new();
    simulation.frame(FrameMark(0), &mut frame);
    let (mut rest, mut views) = (frame.as_slice(), BTreeMap::new());
    while let Some((head, tail)) = rest.split_first_chunk::<10>() {
        let [p0, p1, p2, p3, view, kind, l0, l1, l2, l3] = *head;
        let (value, tail) = tail.split_at(u32::from_le_bytes([l0, l1, l2, l3]) as usize);
        rest = tail;
        if u32::from_le_bytes([p0, p1, p2, p3]) == part {
            let number = match kind {
                0 => f64::from(value[0]),
                _ => f64::from_le_bytes(value.try_into().unwrap()),
            };
            views.insert(view, number);
        }
    }
    views
}

/// What the serial monitor of a board shows.
fn monitor(simulation: &Simulation, board: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    simulation.stream(simulation.monitor(board).unwrap(), 0, &mut bytes);
    bytes
}

fn monitor_times(simulation: &Simulation, board: &str) -> Vec<SerialByte> {
    let mut bytes = Vec::new();
    simulation.serial(simulation.monitor(board).unwrap(), 0, &mut bytes);
    bytes
}

/// The changes of a pin up to `end`, in picoseconds.
fn edges_until(simulation: &mut Simulation, pin: &str, end: SimTime) -> Vec<(u64, Level)> {
    let (part, pin) = pin.split_once(':').unwrap();
    let probe = simulation.probe(&PinRef::new(part, pin), 1 << 20).unwrap();
    run(simulation, end);
    let mut edges: Vec<Edge> = Vec::new();
    simulation.edges(probe, 0, &mut edges);
    edges.iter().map(|e| (e.at.ps(), e.level)).collect()
}
