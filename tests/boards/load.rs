// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Circuits that cannot be simulated, and where they say it.

use crate::{assembled, library, unos, wire};
use eon_prova_engine::firmware::Segment;
use eon_prova_engine::kernel::LoadError as KernelError;
use eon_prova_engine::{
    AttrValue, Circuit, Limits, LoadError, Notice, Options, PartSpec, PinRef, ProbeError,
    ProgramProblem, Simulation,
};

fn board(id: &str) -> PartSpec {
    PartSpec::new(id, "arduino-uno-r3")
}

fn error_of(circuit: &Circuit) -> LoadError {
    let made = Simulation::new(circuit, &library(), &Options::default());
    made.err().unwrap()
}

fn only(part: PartSpec) -> Circuit {
    Circuit {
        parts: vec![part],
        ..Circuit::default()
    }
}

#[test]
fn an_id_is_1_to_64_plain_letters() {
    let long = "x".repeat(65);
    for id in ["", "a/b", "a:b", "a b", "ü", "a\n", "~", &long] {
        assert_eq!(error_of(&only(board(id))), LoadError::PartId(id.into()));
    }
    let two = Circuit {
        parts: vec![board("a"), board("a")],
        ..Circuit::default()
    };
    let same = KernelError::SamePart("a".into());
    assert_eq!(error_of(&two), LoadError::Circuit(same));
}

#[test]
fn a_type_has_to_be_in_the_library() {
    let expected = LoadError::UnknownType {
        part: "a".into(),
        kind: "arduino-uno".into(),
    };
    assert_eq!(error_of(&only(PartSpec::new("a", "arduino-uno"))), expected);
}

#[test]
fn attributes_have_a_kind_and_a_range() {
    let text = |t: &str| AttrValue::from(t);
    for (name, value) in [
        ("clock_hz", f64::NAN.into()),
        ("clock_hz", f64::INFINITY.into()),
        ("clock_hz", 0.0.into()),
        ("clock_hz", (-16e6).into()),
        ("clock_hz", 16e6_f64.next_up().into()),
        ("clock_hz", 1e12.into()),
        ("clock_hz", text("16000000")),
        ("clock_ppm", 1e6.into()),
        ("clock_ppm", 0.5.into()),
        ("power", text("battery")),
        ("power", 5.0.into()),
        ("baud", text("fast")),
        ("baud", 0.0.into()),
        ("baud", (-0.0).into()),
        ("baud", f64::NAN.into()),
    ] {
        let expected = LoadError::Attribute {
            part: "a".into(),
            name: name.into(),
        };
        let part = board("a").with(name, value.clone());
        assert_eq!(error_of(&only(part)), expected, "{name} {value:?}");
    }
    let twice = board("a").with("baud", 9600.0).with("baud", 9600.0);
    assert!(matches!(
        error_of(&only(twice)),
        LoadError::Attribute { .. }
    ));
    let good = board("a").with("baud", "auto").with("power", "usb");
    let good = good.with("clock_hz", 16e6).with("colour", "blue");
    let (_, notices) = Simulation::new(&only(good), &library(), &Options::default()).unwrap();
    let expected = Notice::UnknownAttribute {
        part: "a".into(),
        name: "colour".into(),
    };
    assert_eq!(notices, [expected]);
}

#[test]
fn a_program_needs_one_chip_that_it_fits() {
    let program = || assembled("nop");
    let mut gate = only(PartSpec::new("gate", "buffer"));
    gate.programs.push(("gate".into(), program()));
    let mut nowhere = unos(&[], &[]);
    nowhere.programs.push(("nowhere".into(), program()));
    let mut twice = unos(&[("a", "nop")], &[]);
    twice.programs.push(("a".into(), program()));
    let mut behind = unos(&[("a", "nop")], &[]);
    behind.programs[0].1.segments = vec![Segment {
        address: 0x7fff,
        bytes: vec![0, 0],
    }];
    let mut far = behind.clone();
    far.programs[0].1.segments[0].address = u32::MAX;
    let mut eeprom = unos(&[("a", "nop")], &[]);
    eeprom.programs[0].1.eeprom = Some(vec![0; 1025]);
    for (circuit, part, problem) in [
        (gate, "gate", ProgramProblem::NoChip),
        (nowhere, "nowhere", ProgramProblem::NoChip),
        (twice, "a", ProgramProblem::Two),
        (behind, "a", ProgramProblem::Size),
        (far, "a", ProgramProblem::Size),
        (eeprom, "a", ProgramProblem::Size),
    ] {
        let part = part.into();
        assert_eq!(error_of(&circuit), LoadError::Program { part, problem });
    }
    let mut last = unos(&[("a", "nop")], &[]);
    last.programs[0].1.segments = vec![Segment {
        address: 0x7ffe,
        bytes: vec![0],
    }];
    last.programs[0].1.eeprom = Some(vec![7; 1024]);
    assert!(Simulation::new(&last, &library(), &Options::default()).is_ok());
}

#[test]
fn a_wrong_wire_is_named_by_its_place_in_the_circuit() {
    let circuit = unos(&[("a", "nop")], &["a:1 a:2", "a:3 a:13x"]);
    let pin = PinRef::new("a", "13x");
    let expected = KernelError::UnknownPin { wire: 1, pin };
    assert_eq!(error_of(&circuit), LoadError::Circuit(expected));
    let circuit = unos(&[("a", "nop")], &["a:5V a:GND.1"]);
    let error = error_of(&circuit);
    assert!(matches!(
        error,
        LoadError::Circuit(KernelError::Supplies(..))
    ));
    assert!(error.to_string().contains("one net at two voltages"));
}

#[test]
fn there_is_a_limit_before_anything_large_is_built() {
    let boards = |n: usize| Circuit {
        parts: (0..n).map(|i| board(&format!("b{i}"))).collect(),
        connections: vec![wire("b0:1 b0:2"); 3],
        ..Circuit::default()
    };
    let what = |circuit: &Circuit, limits: Limits| {
        let options = Options {
            limits,
            ..Options::default()
        };
        match Simulation::new(circuit, &library(), &options).err() {
            Some(LoadError::Circuit(KernelError::TooMany { what, limit, .. })) => (what, limit),
            other => panic!("{other:?}"),
        }
    };
    let limits = Limits::default;
    assert_eq!(what(&boards(65), limits()), ("chips", 64));
    assert_eq!(what(&boards(5_000), limits()), ("parts", 4_096));
    let wires = Limits {
        wires: 2,
        ..limits()
    };
    assert_eq!(what(&boards(1), wires), ("wires", 2));
}

#[test]
fn only_pins_that_exist_can_be_probed_and_only_controls_that_exist_moved() {
    let circuit = unos(&[("a", "nop")], &[]);
    let (mut simulation, _) = Simulation::new(&circuit, &library(), &Options::default()).unwrap();
    for (part, pin) in [("a", "14"), ("b", "13"), ("a", "GND.1")] {
        let probe = simulation.probe(&PinRef::new(part, pin), 1);
        assert_eq!(probe, Err(ProbeError::UnknownPin), "{part}:{pin}");
    }
    assert!(simulation.probe(&PinRef::new("a/mcu", "PB6"), 1).is_ok());
    assert!(simulation.control("a", "wheel").is_none());
    assert!(simulation.control("a/usb", "serial").is_none());
    assert!(simulation.monitor("b").is_none());
}
