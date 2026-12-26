// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The circuit whose trace hash is the same everywhere, and what it takes to make it. The tests here use it,
//! and so does `wasm-check/`, which takes this file and `programs.rs` as they are: keep both free of
//! anything else from the tests.

use crate::programs::{blink, echo, ping_pong, EIGHT_N_ONE};
use eon_prova_engine::firmware::{Image, Segment, Target};
use eon_prova_engine::kernel::{
    Behaviour, Causes, Ctx, Delay, Drive, Of, PartSpec as KernelPart, PinRole, PinSpec, Sense,
};
use eon_prova_engine::{
    Builder, Circuit, ControlValue, InputEvent, LoadError, Options, PartLibrary, PartSpec, PinRef,
    RunStatus, SimTime, Simulation, Span, TraceMode, Work,
};

pub const fn us(n: u64) -> SimTime {
    SimTime::ZERO.after(Span::from_us(n))
}

pub fn assembled(source: &str) -> Image {
    let bytes = eon_prova_avrasm::assemble(source).unwrap().bytes;
    Image {
        target: Target::Avr,
        segments: vec![Segment { address: 0, bytes }],
        eeprom: None,
        ignored: Vec::new(),
    }
}

/// Unos with these ids and programs, and wires written as `a:1 b:0`.
pub fn unos(boards: &[(&str, &str)], wires: &[&str]) -> Circuit {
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

pub fn wire(text: &str) -> (PinRef, PinRef) {
    let (a, b) = text.split_once(' ').unwrap();
    let pin = |text: &str| {
        let (part, pin) = text.split_once(':').unwrap();
        PinRef::new(part, pin)
    };
    (pin(a), pin(b))
}

/// What comes with the engine, and a gate that says after 8 ns what it is told.
pub fn library() -> PartLibrary {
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

pub fn load(circuit: &Circuit, options: &Options) -> Simulation {
    let (simulation, notices) = Simulation::new(circuit, &library(), options).unwrap();
    assert_eq!(notices, []);
    simulation
}

/// Long enough for the views to close once.
pub const END: SimTime = us(18_000);

/// Two boards that talk through a gate one way and a wire the other, with clocks that differ; one that
/// answers what is typed; one that only blinks.
pub fn circuit() -> Circuit {
    let mut circuit = unos(
        &[
            ("a", &ping_pong(true, EIGHT_N_ONE)),
            ("b", &ping_pong(false, EIGHT_N_ONE)),
            ("echo", &echo()),
            ("blink", &blink(90)),
        ],
        &[
            "a:1 gate:IN",
            "gate:OUT b:0",
            "b:1 a:0",
            "gate:VCC a:5V",
            "gate:GND a:GND.1",
        ],
    );
    circuit.parts[1] = circuit.parts[1].clone().with("clock_ppm", 137.0);
    circuit.parts.push(PartSpec::new("gate", "buffer"));
    circuit
}

pub fn options() -> Options {
    Options {
        trace: TraceMode::Hash,
        ..Options::default()
    }
}

/// What a person does.
fn inputs(simulation: &Simulation) -> Vec<InputEvent> {
    let serial = simulation.control("echo", "serial").unwrap();
    let button = simulation.control("blink", "reset").unwrap();
    let event = |at: u64, control: eon_prova_engine::Control, value| InputEvent {
        at: SimTime::from_ps(at),
        part: control.part,
        control: control.number,
        value,
    };
    vec![
        event(
            3_000_000_001,
            serial,
            ControlValue::Bytes(b"what a day".to_vec()),
        ),
        event(9_000_000_000, button, ControlValue::Number(1.0)),
        event(9_100_000_007, button, ControlValue::Number(0.0)),
        event(
            20_000_000_000,
            serial,
            ControlValue::Bytes(vec![0, 0xff, 0x55]),
        ),
    ]
}

pub fn whole(circuit: &Circuit) -> Simulation {
    let mut simulation = load(circuit, &options());
    for event in inputs(&simulation) {
        simulation.input_at(event).unwrap();
    }
    simulation
}

/// The hash is the same on every system. If it changes, so has what a simulation gives; the commit that
/// changes it says why.
pub const HASH: u64 = 0x515b_0bba_429e_8436;

/// One run of the circuit from its load to [`END`]: its hash.
pub fn one_run() -> u64 {
    let mut simulation = whole(&circuit());
    let status = simulation.run_until(END, Work::new(u64::MAX));
    assert_eq!(status, RunStatus::Reached);
    assert_eq!(simulation.diagnostics(), []);
    simulation.trace_hash()
}

pub const ISLAND_HASH: u64 = 0xd8a0_09f3_ad05_ab23;

/// A pin that toggles into a resistor and an LED, which the solver does: the trace, the current and its
/// integral.
pub fn island_run() -> u64 {
    let toggle = "sbi 0x04, 5\n loop: sbi 0x03, 5\n rjmp loop";
    let mut circuit = unos(
        &[("uno", toggle)],
        &["uno:13 r:1", "r:2 led:A", "led:C uno:GND.1"],
    );
    circuit
        .parts
        .push(PartSpec::new("r", "resistor").with("ohms", 220.0));
    circuit.parts.push(PartSpec::new("led", "led"));
    let mut simulation = load(&circuit, &options());
    let status = simulation.run_until(us(100), Work::new(u64::MAX));
    assert_eq!(status, RunStatus::Reached);
    let led = simulation.element("led", 0).unwrap();
    let bits = led.amps.to_bits().rotate_left(1) ^ led.amp_seconds.to_bits().rotate_left(2);
    simulation.trace_hash() ^ bits
}
