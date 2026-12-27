// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno that reads the wiper of a potentiometer across its supply.

use crate::adc::{converting, result};
use crate::golden::{assembled, library, options, us, wire};
use crate::run;
use eon_prova_engine::{Circuit, ControlValue, LoadError, Metered, PartSpec, Simulation, Span};

fn circuit(part: PartSpec) -> Circuit {
    Circuit {
        parts: vec![PartSpec::new("uno", "arduino-uno-r3"), part],
        connections: ["uno:5V rv:VCC", "rv:GND uno:GND.1", "rv:SIG uno:A0"]
            .map(wire)
            .into(),
        programs: vec![("uno".into(), assembled(&converting("", 0x40, 0xc4)))],
        ..Circuit::default()
    }
}

/// The middle is step 512 itself, and the solver is a rounding below it, as for a divider in `adc.rs`.
fn assert_reads(simulation: &Simulation, position: f64, code: u16) {
    let found = result(simulation);
    let off = u16::from((position - 0.5).abs() < 0.1);
    assert!(found.abs_diff(code) <= off, "{position}: {found} {code}");
}

fn turn(simulation: &mut Simulation, position: f64) {
    let control = simulation.control("rv", "position").unwrap();
    let value = ControlValue::Number(position);
    simulation.input(control, value).unwrap();
}

/// 1 ohm stays at each end of 10 kilohm: 5 V * (1 + p * 9998) / 10000 * 1024 / 5 V, rounded down.
const CODES: [(f64, u16); 5] = [(0.0, 0), (0.25, 256), (0.5, 512), (0.75, 767), (1.0, 1023)];

#[test]
fn the_converter_follows_the_wiper_while_it_is_moved() {
    for kind in ["potentiometer", "slide-potentiometer"] {
        let circuit = circuit(PartSpec::new("rv", kind));
        let (mut simulation, notices) = Simulation::new(&circuit, &library(), &options()).unwrap();
        assert_eq!(notices, []);
        let mut steps = 0;
        // Out of the track is its end.
        let beyond = [(3.0, 1023), (-1.0, 0)];
        for (position, code) in CODES
            .into_iter()
            .chain(CODES.into_iter().rev())
            .chain(beyond)
        {
            turn(&mut simulation, position);
            steps += 1;
            run(&mut simulation, us(1000 * steps));
            assert_reads(&simulation, position, code);
        }
        assert_eq!(simulation.diagnostics().len(), 0, "{kind}");
    }
}

#[test]
fn it_starts_where_the_project_says() {
    for (position, code) in CODES {
        let part = PartSpec::new("rv", "potentiometer").with("position", position);
        let circuit = circuit(part);
        let (mut simulation, _) = Simulation::new(&circuit, &library(), &options()).unwrap();
        run(&mut simulation, us(1000));
        assert_reads(&simulation, position, code);
    }
    for (name, value) in [("ohms", 1.0), ("position", 1.5)] {
        let circuit = circuit(PartSpec::new("rv", "potentiometer").with(name, value));
        let refused = Simulation::new(&circuit, &library(), &options()).err();
        assert!(
            matches!(refused, Some(LoadError::Attribute { .. })),
            "{name}"
        );
    }
}

#[test]
fn each_half_has_a_meter_and_takes_its_share() {
    let part = PartSpec::new("rv", "potentiometer").with("ohms", 1000.0);
    let (mut simulation, _) = Simulation::new(&circuit(part), &library(), &options()).unwrap();
    simulation.start_meters(Span::from_secs(4)).unwrap();
    for (end, position) in [(1, 0.25), (2, 0.75)] {
        turn(&mut simulation, position);
        run(&mut simulation, us(1000 * end));
        // 5 mA through 1 kilohm; element 0 is the part above the wiper.
        let below = 1.0 + position * 998.0;
        for (number, ohms) in [(0, 1000.0 - below), (1, below)] {
            let meter = simulation.meters().iter().position(|m| {
                matches!(m, Metered::Element { part, number: n, .. } if part == "rv" && *n == number)
            });
            let reading = simulation.meter(meter.unwrap()).unwrap();
            assert!((reading.amps - 0.005).abs() < 1e-9, "{reading:?}");
            assert!((reading.volts - 0.005 * ohms).abs() < 1e-9, "{reading:?}");
        }
    }
}
