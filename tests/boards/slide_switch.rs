// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno with a slide switch.

use crate::golden::{assembled, library, options, us, wire};
use crate::run;
use eon_prova_engine::{
    Circuit, ControlValue, Diagnostic, InputError, Level, LoadError, Options, PartSpec, PinRef,
    SimTime, Simulation, Span,
};

/// Pins 2 and 3 with their pull-ups; pins 12 and 13 are what they read.
const COPY: &str = "ldi r16, 0x30\n out 0x04, r16\n ldi r16, 0x0c\n out 0x0b, r16\n loop: in r16, 0x09\n lsl r16\n lsl r16\n andi r16, 0x30\n out 0x05, r16\n rjmp loop";
const REST: &str = "end: rjmp end";

fn circuit(program: &str, parts: Vec<PartSpec>, wires: &[&str]) -> Circuit {
    let mut all = vec![PartSpec::new("uno", "arduino-uno-r3")];
    all.extend(parts);
    Circuit {
        parts: all,
        connections: wires.iter().map(|w| wire(w)).collect(),
        programs: vec![("uno".into(), assembled(program))],
        ..Circuit::default()
    }
}

fn simulation(circuit: &Circuit) -> Simulation {
    let (simulation, notices) = Simulation::new(circuit, &library(), &options()).unwrap();
    assert_eq!(notices, []);
    simulation
}

fn switch() -> PartSpec {
    PartSpec::new("sw", "slide-switch")
}

fn slide(simulation: &mut Simulation, value: f64) -> SimTime {
    let control = simulation.control("sw", "position").unwrap();
    let value = ControlValue::Number(value);
    simulation.input(control, value).unwrap()
}

/// Common to ground, the ends to pins 2 and 3.
const SELECT: [&str; 3] = ["sw:2 uno:GND.1", "sw:1 uno:2", "sw:3 uno:3"];

#[test]
fn it_breaks_before_it_makes() {
    let mut simulation = simulation(&circuit(COPY, vec![switch()], &SELECT));
    let pins = ["2", "3"].map(|pin| {
        let pin = PinRef::new("uno", pin);
        simulation.probe(&pin, 100).unwrap()
    });
    run(&mut simulation, us(1_000));
    // Left, right, the same again, left.
    let mut moved = Vec::new();
    for (turn, value) in [1.0, 1.0, 0.0].into_iter().enumerate() {
        moved.push(slide(&mut simulation, value));
        run(&mut simulation, us(3_000 * (turn as u64 + 1) + 1_000));
    }
    let edges = pins.map(|probe| {
        let mut edges = Vec::new();
        simulation.edges(probe, 0, &mut edges);
        edges.iter().map(|e| (e.at, e.level)).collect::<Vec<_>>()
    });
    let after = |at: SimTime, ns: u64| at.after(Span::from_ns(ns));
    let open = |at| (after(at, 1), Level::High);
    let close = |at| (after(at, 1_000_001), Level::Low);
    // Only the changes after the start: the pull-ups come first.
    let late = |edges: &[(SimTime, Level)]| -> Vec<(SimTime, Level)> {
        edges.iter().filter(|e| e.0 > us(500)).copied().collect()
    };
    assert_eq!(late(&edges[0]), [open(moved[0]), close(moved[2])]);
    assert_eq!(late(&edges[1]), [close(moved[0]), open(moved[2])]);
    assert_eq!(simulation.diagnostics(), []);
}

#[test]
fn a_move_back_before_it_has_closed_starts_the_break_again() {
    let mut simulation = simulation(&circuit(COPY, vec![switch()], &SELECT));
    run(&mut simulation, us(1_000));
    slide(&mut simulation, 1.0);
    run(&mut simulation, us(1_500));
    slide(&mut simulation, 0.0);
    run(&mut simulation, us(2_400));
    let volts = |s: &Simulation, pin| s.pin(&PinRef::new("uno", pin)).unwrap().volts;
    assert!(volts(&simulation, "2") > 4.0 && volts(&simulation, "3") > 4.0);
    run(&mut simulation, us(2_600));
    assert!(volts(&simulation, "2") < 0.1 && volts(&simulation, "3") > 4.0);
}

/// Pin 1 to the supply and pin 3 to ground: any moment with both contacts closed would draw 25 A.
#[test]
fn the_ends_are_never_joined() {
    let wires = ["sw:1 uno:5V", "sw:3 uno:GND.1"];
    for start in ["left", "right"] {
        let sw = switch().with("position", start);
        let mut simulation = simulation(&circuit(REST, vec![sw], &wires));
        for turn in 0..40_u64 {
            slide(&mut simulation, f64::from(u8::from(turn % 2 == 0)));
            // Shorter and longer than the break.
            run(&mut simulation, us((turn + 1) * 900 + turn % 3 * 100));
            for contact in [0, 1] {
                assert!(simulation.element("sw", contact).unwrap().amps.abs() < 1e-6);
            }
        }
        assert_eq!(simulation.diagnostics(), []);
    }
}

#[test]
fn the_right_contact_carries_the_current_that_its_meter_counts() {
    let r = PartSpec::new("r", "resistor").with("ohms", 1_000.0);
    let sw = switch().with("position", "right").with("bounce", 1.0);
    let wires = ["uno:5V sw:2", "sw:3 r:1", "r:2 uno:GND.1"];
    let mut simulation = simulation(&circuit(REST, vec![sw, r], &wires));
    simulation.start_meters(Span::from_ms(100)).unwrap();
    run(&mut simulation, us(200_000));
    assert!(simulation.element("sw", 0).unwrap().amps.abs() < 1e-9);
    let right = simulation.element("sw", 1).unwrap().amps;
    assert!((right - 5.0 / 1_000.1).abs() < 1e-9, "{right}");
    let meters: Vec<f64> = (0..simulation.meters().len())
        .filter(|&n| format!("{:?}", simulation.meters()[n]).contains("\"sw\", number: 1"))
        .map(|n| simulation.meter(n).unwrap().amps)
        .collect();
    assert_eq!(meters.len(), 1);
    assert!((meters[0] - right).abs() < 1e-12, "{meters:?}");
}

#[test]
fn too_much_current_through_a_contact_is_told() {
    let r = PartSpec::new("r", "resistor")
        .with("ohms", 10.0)
        .with("max_watts", 10.0);
    let wires = ["uno:5V sw:2", "sw:1 r:1", "r:2 uno:GND.1"];
    let circuit = circuit(REST, vec![switch(), r], &wires);
    let mut simulation = simulation(&circuit);
    run(&mut simulation, us(40_000));
    let told = &simulation.diagnostics()[0].what;
    assert_eq!(told.code, Diagnostic::PART_OVER_CURRENT);
    assert_eq!(told.pins, [1, 0]);
}

#[test]
fn hostile_attributes_and_values_are_refused_or_taken_as_a_move() {
    let load = |part: PartSpec| {
        let circuit = Circuit {
            parts: vec![part],
            ..Circuit::default()
        };
        Simulation::new(&circuit, &library(), &Options::default())
    };
    for (name, value) in [("position", "middle"), ("position", ""), ("bounce", "no")] {
        let refused = load(switch().with(name, value)).err();
        assert!(
            matches!(refused, Some(LoadError::Attribute { .. })),
            "{name} {value}"
        );
    }
    for bad in [2.0, -1.0, f64::NAN] {
        assert!(load(switch().with("bounce", bad)).is_err());
        assert!(load(switch().with("position", bad)).is_err());
    }
    let (mut simulation, _) = load(switch()).unwrap();
    let control = simulation.control("sw", "position").unwrap();
    for bad in [f64::NAN, f64::INFINITY, -1e300, 5e-324, 7.0, -0.0] {
        match simulation.input(control, ControlValue::Number(bad)) {
            Ok(_) | Err(InputError::Number) => {}
            Err(error) => panic!("{error:?}"),
        }
    }
    let _ = simulation.input(control, ControlValue::Bytes(vec![0; 100]));
    run(&mut simulation, us(10_000));
}
