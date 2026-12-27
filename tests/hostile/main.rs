// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Circuits and firmware from people who wish us ill: nothing panics, nothing hangs, no chip breaks the
//! rules of the kernel, and even nonsense gives the same bits every time.
//!
//! `EON_PROVA_HOSTILE=<n>` runs that many seeds, and `EON_PROVA_HOSTILE_FROM=<seed>` begins there. Without
//! them a small number runs. Every seed is one circuit, and none is left out.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "these are tests, also outside the test functions"
)]

#[allow(dead_code, reason = "shared with the fuzz tests of the chip")]
#[path = "../../crates/eon-prova-avr/tests/fuzz/program.rs"]
mod program;
#[allow(dead_code, reason = "shared with the fuzz tests of the chip")]
#[path = "../../crates/eon-prova-avr/tests/fuzz/rng.rs"]
mod rng;

use eon_prova_engine::firmware::{read, Format, Image, Segment, Target};
use eon_prova_engine::kernel::LoadError as KernelError;
use eon_prova_engine::{
    limits, parts, AttrValue, Circuit, Control, ControlValue, FrameMark, InputError, Limits,
    LoadError, Options, PartIx, PartLibrary, PartSpec, PinRef, RunStatus, SimTime, Simulation,
    Span, TraceMode, Work,
};
use rng::Random;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Every register of the chip that something listens to, and those of the serial port again and again.
const REGISTERS: [u16; 60] = [
    0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x35, 0x36, 0x37, 0x3b, 0x3c, 0x3d, 0x3f,
    0x40, 0x41, 0x44, 0x45, 0x46, 0x47, 0x48, 0x4c, 0x4d, 0x4e, 0x5d, 0x5e, 0x5f, 0x60, 0x61, 0x68,
    0x69, 0x6b, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x7a, 0x7c, 0x80, 0x81, 0xb0, 0xb1, 0xb8, 0xbb, 0xbc,
    0xc0, 0xc1, 0xc2, 0xc4, 0xc5, 0xc6, 0xc0, 0xc1, 0xc4, 0xc6, 0xc6, 0xc6,
];

const BOARD_PINS: [&str; 26] = [
    "0", "1", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "A0", "A4",
    "A5.2", "AREF", "VIN", "RESET", "GND.1", "GND.3", "5V", "3.3V",
];
const CHIP_PINS: [&str; 14] = [
    "PD0", "PD1", "PD0", "PD1", "PD2", "PD3", "PD5", "PB0", "PB5", "PC4", "RESET", "GND", "AVCC",
    "AREF",
];

fn bytes(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A program that sets up the serial port for bytes that fit into the time of a run, and then sends and
/// receives between random instructions.
fn talker(random: &mut Random, length: usize) -> Vec<u16> {
    const SEI: u16 = 0x9478;
    let mut words = vec![0x940c, 0x34]; // to the word behind the vectors
    words.resize(0x34, 0x9518); // reti
    let mut store = |register: u16, value: u8| {
        let value = u16::from(value);
        // ldi r16, value; sts register, r16
        words.extend([0xe000 | (value & 0xf0) << 4 | value & 0xf, 0x9300, register]);
    };
    store(0xc1, 0x18 | random.value());
    if random.one_in(2) {
        store(0xc2, random.byte() & 0x3e);
    }
    store(0xc4, random.byte() & 7);
    store(0xc0, random.byte() & 2);
    let start = words.len();
    if random.one_in(2) {
        words.push(SEI);
    }
    words.extend([0x9300, 0xc6]);
    words.extend(program::valid(random, &REGISTERS, length));
    words.extend([0x9310, 0xc6]);
    words.push(0xc000 | (start.wrapping_sub(words.len() + 1) & 0xfff) as u16); // rjmp start
    words
}

/// A program that starts conversions with anything in the registers of the ADC, between random instructions.
fn converter(random: &mut Random, length: usize) -> Vec<u16> {
    const SEI: u16 = 0x9478;
    let mut words = vec![0x940c, 0x34]; // to the word behind the vectors
    words.resize(0x34, 0x9518); // reti
    if random.one_in(2) {
        words.push(SEI);
    }
    let start = words.len();
    // ADMUX, ADCSRB, DIDR0 and ADCSRA, which switches on and mostly starts.
    let adcsra = random.byte() | 0x80 | if random.one_in(8) { 0 } else { 0x40 };
    for (register, value) in [(0x7c, random.byte()), (0x7b, random.byte()), (0x7a, adcsra)] {
        let value = u16::from(value);
        words.extend([0xe000 | (value & 0xf0) << 4 | value & 0xf, 0x9300, register]);
    }
    words.extend(program::valid(random, &REGISTERS, length));
    words.push(0xc000 | (start.wrapping_sub(words.len() + 1) & 0xfff) as u16); // rjmp start
    words
}

/// Limits of the parts: the least and the most there are, some that are passed, and a few that are none.
/// Streams of their own keep the circuit of each seed.
fn with_limits(random: &mut Random, circuit: &mut Circuit) {
    for part in &mut circuit.parts {
        for limit in limits(&part.kind) {
            let value = match random.below(200) {
                0 => number(random),
                1..25 => 5e-324,
                25..45 => f64::MAX,
                45..100 => limit.default / f64::from(1 + random.below(1_000) as u32),
                _ => continue,
            };
            part.attrs.push((limit.attribute.into(), value.into()));
        }
    }
}

/// Potentiometers on the analog pins and AREF of the boards, and programs that convert. Streams of their
/// own, like those of `with_parts`.
fn with_analog(random: &mut Random, circuit: &mut Circuit) {
    const WIPERS: [&str; 7] = ["A0", "A1", "A2", "A3", "A4", "A5", "AREF"];
    for (_, image) in &mut circuit.programs {
        if !random.one_in(4) {
            let length = 1 + random.below(20) as usize;
            image.segments = vec![Segment {
                address: 0,
                bytes: bytes(&converter(random, length)),
            }];
        }
    }
    let boards: Vec<String> = circuit
        .parts
        .iter()
        .filter(|p| p.kind == "arduino-uno-r3")
        .map(|p| p.id.clone())
        .collect();
    for name in ["x", "y"] {
        let kind = random.pick(&["potentiometer", "slide-potentiometer"]);
        let mut part = PartSpec::new(name, kind);
        if random.one_in(4) {
            part = part.with(random.pick(&["ohms", "position"]), number(random));
        }
        circuit.parts.push(part);
        if boards.is_empty() {
            continue;
        }
        let board = &boards[random.below(boards.len() as u64) as usize];
        let wiper = random.pick(&WIPERS);
        for (pin, header) in [("SIG", wiper), ("VCC", "5V"), ("GND", "GND.1")] {
            // Now and then an end or the wiper stays open, or goes anywhere.
            let header = if random.one_in(10) {
                random.pick(&BOARD_PINS)
            } else {
                header
            };
            if !random.one_in(10) {
                let wire = (PinRef::new(name, pin), PinRef::new(board, header));
                circuit.connections.push(wire);
            }
        }
    }
}

/// The parts that the other makers put into a circuit.
const OWN: [&str; 11] = [
    "arduino-uno-r3",
    "atmega328p",
    "resistor",
    "led",
    "pushbutton-6mm",
    "pushbutton",
    "potentiometer",
    "slide-potentiometer",
    "breadboard-half",
    "breadboard-full",
    "breadboard-mini",
];

/// The other small parts, with their pins anywhere on the boards and now and then a value that is none. They
/// have the names of the potentiometers, so that `turn` moves what can be moved.
fn with_small(random: &mut Random, circuit: &mut Circuit) {
    let boards: Vec<String> = circuit
        .parts
        .iter()
        .filter(|p| p.kind == "arduino-uno-r3")
        .map(|p| p.id.clone())
        .collect();
    for name in ["x", "y"] {
        // Every part that has no maker of its own here, with its pins and attributes as it describes them.
        let others: Vec<_> = parts().iter().filter(|p| !OWN.contains(&p.kind)).collect();
        let small = random.pick(&others);
        let kind = small.kind;
        let pins = small.pins.names();
        let attributes: Vec<&str> = small.properties.iter().map(|p| p.name).collect();
        let mut part = PartSpec::new(name, kind);
        while random.one_in(10) {
            let value = match random.below(4) {
                0 => AttrValue::Number(number(random)),
                1 => AttrValue::Number(1.0),
                _ => AttrValue::Text(
                    random
                        .pick(&["left", "right", "anode", "cathode", ""])
                        .into(),
                ),
            };
            part = part.with(random.pick(&attributes), value);
        }
        circuit.parts.push(part);
        if boards.is_empty() {
            continue;
        }
        for pin in &pins {
            let board = &boards[random.below(boards.len() as u64) as usize];
            if !random.one_in(6) {
                let header = PinRef::new(board, random.pick(&BOARD_PINS));
                circuit.connections.push((PinRef::new(name, pin), header));
            }
        }
    }
}

/// Mostly programs that set up the chip and run, sometimes words that mean nothing, a file with anything in
/// it, or an image that no file reader would give.
fn image(random: &mut Random) -> Image {
    let length = 1 + random.below(60) as usize;
    let words = match random.below(8) {
        0 => program::words(random, length),
        1 => program::valid(random, &REGISTERS, length),
        2..=4 => talker(random, length),
        _ => program::set_up(random, &REGISTERS, length),
    };
    let mut image = Image {
        target: Target::Avr,
        segments: vec![Segment {
            address: 0,
            bytes: bytes(&words),
        }],
        eeprom: random.one_in(4).then(|| bytes(&words)),
        ignored: Vec::new(),
    };
    match random.below(40) {
        0 => {
            let file: Vec<u8> = (0..random.below(300)).map(|_| random.byte()).collect();
            let limits = eon_prova_engine::firmware::Limits::default();
            let formats = [Format::IntelHex, Format::Elf];
            let format = random.pick(&formats);
            if let Ok(read) = read(&file, format, Target::Avr, limits) {
                image = read;
            }
        }
        // Up to the end of the memory, over it, and far behind.
        1 => image.segments[0].address = random.pick(&[0x7f00, 0x7fff, 0x8000, u32::MAX]),
        // Two on top of each other, in the wrong order.
        2 => image.segments.insert(
            0,
            Segment {
                address: random.word().into(),
                bytes: vec![random.byte(); 9],
            },
        ),
        3 => image.segments.clear(),
        4 => image.eeprom = Some(vec![7; random.pick(&[0, 1024, 1025, 70_000])]),
        _ => {}
    }
    image
}

fn id(random: &mut Random) -> String {
    const IDS: [&str; 6] = ["a", "b", "c", "d", "a", "b"];
    match random.below(200) {
        0 => "a/mcu".into(),
        1 => "\u{202e}\0:".into(),
        2 => "x".repeat(random.below(200) as usize),
        _ => random.pick(&IDS).into(),
    }
}

fn number(random: &mut Random) -> f64 {
    match random.below(6) {
        0 => f64::from_bits(random.next()),
        1 => random.pick(&[f64::NAN, f64::INFINITY, -0.0, f64::MAX, 5e-324]),
        2 => random.pick(&[32e3, 32e6, 32e6 + 1.0, 2e6, 50.0, 2e5, -2e5]),
        _ => random.below(30_000_000) as f64,
    }
}

fn part(random: &mut Random, id: &str) -> PartSpec {
    let kinds = ["arduino-uno-r3", "arduino-uno-r3", "atmega328p"];
    let kind = if random.one_in(300) {
        "nothing"
    } else {
        random.pick(&kinds)
    };
    let mut part = PartSpec::new(id, kind);
    while random.one_in(4) {
        let name = random.pick(&["clock_hz", "clock_ppm", "baud", "power", "colour"]);
        let value = match (name, random.below(12)) {
            (_, 0) => AttrValue::Number(number(random)),
            (_, 1) => AttrValue::Text("\u{0}auto".into()),
            ("clock_hz", _) => (32_000 + random.below(31_000_000))
                .to_string()
                .parse()
                .map_or(AttrValue::Number(16e6), AttrValue::Number),
            ("clock_ppm", _) => AttrValue::Number(random.below(400_000) as f64 - 200e3),
            ("baud", _) => AttrValue::Number(50.0 + random.below(1_999_000) as f64),
            _ => AttrValue::Text("usb".into()),
        };
        part = part.with(name, value);
    }
    part
}

fn circuit(random: &mut Random) -> Circuit {
    let mut circuit = Circuit::default();
    let boards = random.pick(&[0, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 3, 3, 3]);
    for name in ["a", "b", "c"].into_iter().take(boards) {
        let name = if random.one_in(100) {
            id(random)
        } else {
            name.into()
        };
        circuit.parts.push(part(random, &name));
        let name = if random.one_in(100) { id(random) } else { name };
        if !random.one_in(10) {
            circuit.programs.push((name, image(random)));
        }
    }
    let parts = circuit.parts.clone();
    let pin = |random: &mut Random| {
        let Some(part) = parts.get(random.below(boards.max(1) as u64) as usize) else {
            return PinRef::new("a", "0");
        };
        let of_board = (part.kind == "arduino-uno-r3") != random.one_in(100);
        let name = if of_board {
            random.pick(&BOARD_PINS)
        } else {
            random.pick(&CHIP_PINS)
        };
        if random.one_in(100) {
            PinRef::new(&id(random), name)
        } else {
            PinRef::new(&part.id, name)
        }
    };
    for _ in 0..random.below(6) {
        let wire = (pin(random), pin(random));
        circuit.connections.push(wire);
    }
    for part in &parts {
        // Bare chips need a supply.
        let chip = part.kind == "atmega328p";
        let supply = circuit.parts.iter().find(|p| p.kind == "arduino-uno-r3");
        if let (true, Some(board)) = (chip, supply) {
            let wire = |a: &str, b: &str| (PinRef::new(&part.id, a), PinRef::new(&board.id, b));
            let wires = [wire("VCC", "5V"), wire("GND", "GND.1")];
            circuit.connections.extend(wires);
        }
    }
    circuit
}

/// Resistors, LEDs, breadboards and parts that nobody knows, between the pins of the boards. A stream of
/// its own, so that the circuit under them is the same as without them.
fn with_parts(random: &mut Random, circuit: &mut Circuit) {
    let boards: Vec<String> = circuit
        .parts
        .iter()
        .filter(|p| p.kind == "arduino-uno-r3")
        .map(|p| p.id.clone())
        .collect();
    let mut ends = Vec::new();
    for name in ["x", "y", "z", "w"]
        .into_iter()
        .take(1 + random.below(4) as usize)
    {
        let (kind, pins): (&str, &[&str]) = match random.below(5) {
            0 | 1 => ("resistor", &["1", "2"]),
            2 => ("led", &["A", "C"]),
            3 => ("breadboard-half", &["1a", "1e", "1f", "tp.1", "bn.25"]),
            _ => ("unsupported", &["p", "q"]),
        };
        let mut part = PartSpec::new(name, kind);
        if kind == "resistor" && random.one_in(2) {
            let ohms = match random.below(8) {
                0 => number(random),
                1 => 1e-3,
                2 => 1e12,
                _ => f64::from(1 + random.word()),
            };
            part = part.with("ohms", ohms);
        }
        if kind == "led" && random.one_in(3) {
            part = part.with("color", random.pick(&["red", "blue", "purple", "white"]));
        }
        circuit.parts.push(part);
        ends.extend(pins.iter().map(|pin| PinRef::new(name, pin)));
    }
    for _ in 0..=random.below(8) {
        let pin = |random: &mut Random| {
            if boards.is_empty() || random.one_in(2) {
                return ends[random.below(ends.len() as u64) as usize].clone();
            }
            let board = &boards[random.below(boards.len() as u64) as usize];
            PinRef::new(board, random.pick(&BOARD_PINS))
        };
        let wire = (pin(random), pin(random));
        circuit.connections.push(wire);
    }
}

/// Simulated time for a seed. Short, so that many seeds run; long enough for bytes at a high rate.
const END: SimTime = SimTime::ZERO.after(Span::from_us(300));

/// What one run gives: the hash, how far it came and what it said.
type Outcome = (u64, usize, Vec<u8>);

fn act(random: &mut Random, simulation: &mut Simulation) {
    let value = match random.below(5) {
        0 => ControlValue::Number(number(random)),
        1 => ControlValue::Number(0.0),
        2 => ControlValue::Number(1.0),
        _ => ControlValue::Bytes((0..random.below(20)).map(|_| random.byte()).collect()),
    };
    let name = random.pick(&["serial", "reset"]);
    let control = match simulation.control(random.pick(&["a", "b", "c"]), name) {
        Some(control) if !random.one_in(10) => control,
        _ => Control {
            part: PartIx(random.below(20) as u32),
            number: random.byte() & 3,
        },
    };
    match simulation.input(control, value) {
        Ok(_) | Err(InputError::UnknownControl | InputError::Number) => {}
        Err(error) => panic!("{error:?}"),
    }
}

/// Moves the potentiometers, where there are any.
fn turn(seed: u64, simulation: &mut Simulation) {
    let mut random = Random(seed ^ 0x907);
    for name in ["x", "y"] {
        let Some(control) = simulation.control(name, "position") else {
            continue;
        };
        let value = match random.below(4) {
            0 => number(&mut random),
            _ => random.below(1001) as f64 / 1000.0,
        };
        match simulation.input(control, ControlValue::Number(value)) {
            Ok(_) | Err(InputError::Number) => {}
            Err(error) => panic!("{error:?}"),
        }
    }
}

/// The same person does the same things at the same times; `slices` cuts the way between them.
fn run(seed: u64, simulation: &mut Simulation, slices: bool) -> Outcome {
    let mut person = Random(seed ^ 0x5eed);
    let mut cuts = Random(seed ^ 0xc07);
    let mut calls = 0_u32;
    for part in 1..=4 {
        let to = SimTime::from_ps(END.ps() / 4 * part);
        loop {
            let budget = if slices {
                1 + cuts.below(4_000)
            } else {
                1 << 40
            };
            calls += 1;
            // 300 us are 9 600 cycles of the fastest clock, for at most three chips.
            assert!(calls < 200_000, "it does not get on");
            match simulation.run_until(to, Work::new(budget)) {
                RunStatus::Reached => break,
                RunStatus::Budget(at) if slices => assert!(at <= to),
                other => panic!("{other:?}"),
            }
            if slices && cuts.one_in(20) {
                simulation.frame(FrameMark(0), &mut Vec::new());
                if cuts.one_in(4) {
                    *simulation = simulation.try_clone().unwrap();
                }
            }
        }
        act(&mut person, simulation);
        turn(seed ^ part << 32, simulation);
    }
    let end = SimTime::from_ps(END.ps() + 1_000_000);
    while simulation.run_until(end, Work::new(1 << 40)) != RunStatus::Reached {
        calls += 1;
        assert!(calls < 200_000, "it does not get on");
    }
    let mut bytes = Vec::new();
    for board in ["a", "b", "c"] {
        if let Some(monitor) = simulation.monitor(board) {
            simulation.stream(monitor, 0, &mut bytes);
        }
    }
    (
        simulation.trace_hash(),
        simulation.diagnostics().len(),
        bytes,
    )
}

/// Why a circuit was refused, or that it ran.
/// What is added to the boards of a seed.
#[derive(Clone, Copy, PartialEq)]
enum Added {
    Nothing,
    Parts,
    Analog,
    Small,
}

fn case(seed: u64, added: Added) -> &'static str {
    let mut random = Random(seed);
    let mut circuit = circuit(&mut random);
    match added {
        Added::Nothing => {}
        Added::Parts => with_parts(&mut Random(seed ^ 0xe1e), &mut circuit),
        Added::Analog => with_analog(&mut Random(seed ^ 0xadc), &mut circuit),
        Added::Small => with_small(&mut Random(seed ^ 0x53a11), &mut circuit),
    }
    if added != Added::Nothing {
        with_limits(&mut Random(seed ^ 0x119), &mut circuit);
    }
    let options = Options {
        limits: Limits {
            planned_changes: 1_000,
            serial_bytes: 100,
            serial_times: 10,
            ..Limits::default()
        },
        trace: TraceMode::Hash,
        one_group: random.one_in(2),
    };
    let library = PartLibrary::standard();
    let mut simulation = match Simulation::new(&circuit, &library, &options) {
        Ok((simulation, _)) => {
            for part in &circuit.parts {
                for limit in limits(&part.kind) {
                    let value = simulation.limit(&part.id, limit.attribute).unwrap();
                    assert!(value > 0.0 && value.is_finite());
                }
            }
            simulation
        }
        Err(error) => {
            assert!(!error.to_string().is_empty());
            return match error {
                LoadError::PartId(_) => "part id",
                LoadError::UnknownType { .. } => "type",
                LoadError::Attribute { .. } => "attribute",
                LoadError::Program { .. } => "program",
                LoadError::Circuit(KernelError::UnknownPart { .. }) => "wire to no part",
                LoadError::Circuit(KernelError::UnknownPin { .. }) => "wire to no pin",
                LoadError::Circuit(KernelError::Supplies(..)) => "supplies",
                LoadError::Circuit(KernelError::SamePart(_)) => "same part",
                LoadError::Circuit(KernelError::SupplyNotFixed(_)) => "supply not fixed",
                LoadError::Circuit(KernelError::Element { .. }) => "element",
                LoadError::Circuit(KernelError::SourceLoop { .. }) => "source loop",
                LoadError::Circuit(other) => panic!("{other:?}"),
            };
        }
    };
    let whole = run(seed, &mut simulation, false);
    // Once more, cut into pieces, with the other choice of groups.
    let options = Options {
        one_group: !options.one_group,
        ..options
    };
    let (mut again, _) = Simulation::new(&circuit, &library, &options).unwrap();
    assert_eq!(run(seed, &mut again, true), whole);
    if whole.2.is_empty() {
        "ran"
    } else {
        "ran and spoke"
    }
}

fn setting(name: &str) -> Option<u64> {
    std::env::var(name).ok().map(|text| text.parse().unwrap())
}

#[test]
fn nothing_breaks_the_engine() {
    seeds(Added::Nothing);
}

#[test]
fn nothing_breaks_the_engine_with_parts_between_the_pins() {
    seeds(Added::Parts);
}

#[test]
fn nothing_breaks_the_engine_while_it_converts() {
    seeds(Added::Analog);
}

#[test]
fn nothing_breaks_the_engine_with_small_parts_on_its_pins() {
    seeds(Added::Small);
}

fn seeds(added: Added) {
    let from = setting("EON_PROVA_HOSTILE_FROM").unwrap_or(0);
    let count = setting("EON_PROVA_HOSTILE").unwrap_or(1_500);
    let mut ends: BTreeMap<&str, u64> = BTreeMap::new();
    let mut failed = Vec::new();
    for seed in from..from + count {
        match catch_unwind(AssertUnwindSafe(|| case(seed, added))) {
            Ok(end) => *ends.entry(end).or_default() += 1,
            Err(_) => failed.push(seed),
        }
    }
    println!("{count} seeds from {from}: {ends:?}");
    assert!(failed.is_empty(), "seeds {failed:?}");
    // Most circuits are good enough to run.
    let ran = ends.get("ran").unwrap_or(&0) + ends.get("ran and spoke").unwrap_or(&0);
    assert!(ran * 2 > count, "{ran} ran");
}
