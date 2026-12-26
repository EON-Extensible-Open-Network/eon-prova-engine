// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What boards do together and to a person, with small programs of our own. That one board does what avr8js
//! does is shown in `tests/avr8js`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "these are tests, also outside the test functions"
)]

mod load;
mod programs;
mod same;
mod uart;
mod uno;

use eon_prova_engine::firmware::{Image, Segment, Target};
use eon_prova_engine::kernel::{
    Behaviour, Causes, Ctx, Delay, Drive, Of, PartSpec as KernelPart, PinRole, PinSpec, Sense,
};
use eon_prova_engine::{
    Builder, Circuit, Edge, Level, LoadError, Options, PartLibrary, PartSpec, PinRef, RunStatus,
    SerialByte, SimTime, Simulation, Span, Work,
};

const fn us(n: u64) -> SimTime {
    SimTime::ZERO.after(Span::from_us(n))
}

fn assembled(source: &str) -> Image {
    let bytes = eon_prova_avrasm::assemble(source).unwrap().bytes;
    Image {
        target: Target::Avr,
        segments: vec![Segment { address: 0, bytes }],
        eeprom: None,
        ignored: Vec::new(),
    }
}

/// Unos with these ids and programs, and wires written as `a:1 b:0`.
fn unos(boards: &[(&str, &str)], wires: &[&str]) -> Circuit {
    Circuit {
        parts: boards
            .iter()
            .map(|(id, _)| PartSpec::new(id, "arduino-uno-r3"))
            .collect(),
        connections: wires.iter().map(|w| wire(w)).collect(),
        programs: boards
            .iter()
            .map(|(id, source)| ((*id).into(), assembled(source)))
            .collect(),
        ..Circuit::default()
    }
}

fn wire(text: &str) -> (PinRef, PinRef) {
    let (a, b) = text.split_once(' ').unwrap();
    let pin = |text: &str| {
        let (part, pin) = text.split_once(':').unwrap();
        PinRef::new(part, pin)
    };
    (pin(a), pin(b))
}

/// What comes with the engine, and a gate that says after 8 ns what it is told.
fn library() -> PartLibrary {
    let mut library = PartLibrary::standard();
    library.add("buffer", buffer);
    library
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "every type is built by such a function"
)]
fn buffer(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let sense = Some(Sense {
        fall: 0.8,
        rise: 2.0,
        of: Of::Volts,
    });
    let pin = |name: &str, role, sense| PinSpec {
        name: name.into(),
        role,
        sense,
    };
    let pins = vec![
        pin("IN", PinRole::Io, sense),
        pin("OUT", PinRole::Io, None),
        pin("VCC", PinRole::Supply, None),
        pin("GND", PinRole::Ground, None),
    ];
    part.add(KernelPart::behaviour(part.id(), pins, Box::new(Buffer)));
    Ok(())
}

#[derive(Clone)]
struct Buffer;

impl Behaviour for Buffer {
    fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
        let drive = if ctx.level(0).is_high() {
            Drive::high(1.0 / 50.0)
        } else {
            Drive::low(1.0 / 50.0)
        };
        ctx.drive(1, drive, Delay::new(Span::from_ns(8)));
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(Buffer)
    }
}

fn load(circuit: &Circuit, options: &Options) -> Simulation {
    let (simulation, notices) = Simulation::new(circuit, &library(), options).unwrap();
    assert_eq!(notices, []);
    simulation
}

fn run(simulation: &mut Simulation, end: SimTime) {
    let status = simulation.run_until(end, Work::new(u64::MAX));
    assert_eq!(status, RunStatus::Reached);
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
