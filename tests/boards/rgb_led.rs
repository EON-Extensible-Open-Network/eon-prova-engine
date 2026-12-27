// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno with an RGB LED.

use crate::golden::{assembled, library, options, us, wire};
use crate::run;
use eon_prova_engine::{
    Circuit, Diagnostic, LoadError, Options, PartSpec, SimTime, Simulation, Span,
};

/// Pins 9, 10 and 11 high, or low.
const HIGH: &str = "ldi r16, 0x0e\n out 0x04, r16\n out 0x05, r16\n end: rjmp end";
const LOW: &str = "ldi r16, 0x0e\n out 0x04, r16\n end: rjmp end";
const COLOURS: [(&str, &str); 3] = [("R", "red"), ("G", "green"), ("B", "blue")];

fn circuit(program: &str, parts: Vec<PartSpec>, wires: &[String]) -> Circuit {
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

/// Each colour through its own 220 ohm to its pin; the common end to the supply or to ground.
fn wired(common: &str) -> (Vec<PartSpec>, Vec<String>) {
    let led = PartSpec::new("rgb", "rgb-led").with("common", common);
    let header = if common == "anode" { "5V" } else { "GND.1" };
    let mut parts = vec![led];
    let mut wires = vec![format!("rgb:COM uno:{header}")];
    for (pin, (name, _)) in (9..).zip(COLOURS) {
        parts.push(PartSpec::new(&format!("r{name}"), "resistor").with("ohms", 220.0));
        wires.push(format!("uno:{pin} r{name}:1"));
        wires.push(format!("r{name}:2 rgb:{name}"));
    }
    (parts, wires)
}

/// The current of each colour is that of an `led` of that colour in its place.
#[test]
fn each_colour_is_the_junction_of_its_led() {
    for (common, lit, dark) in [("anode", LOW, HIGH), ("cathode", HIGH, LOW)] {
        let (parts, wires) = wired(common);
        let mut rgb = simulation(&circuit(lit, parts.clone(), &wires));
        run(&mut rgb, us(10_000));
        for (element, (_, color)) in (0..).zip(COLOURS) {
            let single = PartSpec::new("led", "led").with("color", color);
            let (a, c) = if common == "anode" {
                ("uno:5V", "r:1 uno:9")
            } else {
                ("uno:9", "r:1 uno:GND.1")
            };
            let wires = [format!("{a} led:A"), "led:C r:2".into(), c.into()];
            let r = PartSpec::new("r", "resistor").with("ohms", 220.0);
            let mut one = simulation(&circuit(lit, vec![single, r], &wires));
            run(&mut one, us(10_000));
            let want = one.element("led", 0).unwrap().amps;
            let found = rgb.element("rgb", element).unwrap();
            assert!(want > 0.005, "{common} {color} {want}");
            assert!(
                (found.amps - want).abs() < 1e-9,
                "{common} {color} {}",
                found.amps
            );
            assert!(found.amp_seconds > 0.9 * want * 0.01);
        }
        assert_eq!(rgb.diagnostics(), []);
        let mut off = simulation(&circuit(dark, parts, &wires));
        run(&mut off, us(10_000));
        for element in 0..3 {
            assert!(off.element("rgb", element).unwrap().amps.abs() < 1e-6);
        }
    }
}

#[test]
fn the_meters_count_each_colour() {
    let (parts, wires) = wired("cathode");
    let mut simulation = simulation(&circuit(HIGH, parts, &wires));
    simulation.start_meters(Span::from_ms(100)).unwrap();
    run(&mut simulation, us(200_000));
    for element in 0..3_u16 {
        let amps = simulation.element("rgb", element).unwrap().amps;
        let name = format!("\"rgb\", number: {element},");
        let meters: Vec<f64> = (0..simulation.meters().len())
            .filter(|&n| format!("{:?}", simulation.meters()[n]).contains(&name))
            .map(|n| simulation.meter(n).unwrap().amps)
            .collect();
        assert_eq!(meters.len(), 1);
        assert!((meters[0] - amps).abs() < 1e-12, "{meters:?}");
    }
}

/// Without a resistor: the pins of the warnings tell the colours.
#[test]
fn too_much_current_is_told_for_each_colour() {
    for (common, program) in [("anode", LOW), ("cathode", HIGH)] {
        let led = PartSpec::new("rgb", "rgb-led").with("common", common);
        let header = if common == "anode" { "5V" } else { "GND.1" };
        let wires = [
            format!("rgb:COM uno:{header}"),
            "uno:9 rgb:R".into(),
            "uno:11 rgb:B".into(),
        ];
        let mut simulation = simulation(&circuit(program, vec![led], &wires));
        run(&mut simulation, us(40_000));
        let mut told: Vec<Vec<u16>> = simulation
            .diagnostics()
            .iter()
            .filter(|d| d.what.code == Diagnostic::LED_OVER_CURRENT)
            .map(|d| d.what.pins.clone())
            .collect();
        told.sort();
        let want: [[u16; 2]; 2] = if common == "anode" {
            [[3, 0], [3, 2]]
        } else {
            [[0, 3], [2, 3]]
        };
        assert_eq!(told, want);
    }
}

#[test]
fn a_reversed_colour_is_told() {
    let led = PartSpec::new("rgb", "rgb-led");
    let wires = ["rgb:G uno:5V".into(), "rgb:COM uno:GND.1".into()];
    let mut simulation = simulation(&circuit(LOW, vec![led], &wires));
    run(&mut simulation, SimTime::ZERO.after(Span::from_ms(40)));
    let told = &simulation.diagnostics()[0].what;
    assert_eq!(told.code, Diagnostic::REVERSED_PART);
    assert_eq!(told.pins, [3, 1]);
}

#[test]
fn hostile_attributes_are_refused() {
    let load = |part: PartSpec| {
        let circuit = Circuit {
            parts: vec![part],
            ..Circuit::default()
        };
        Simulation::new(&circuit, &library(), &Options::default())
    };
    let led = || PartSpec::new("rgb", "rgb-led");
    for bad in [led().with("common", "both"), led().with("common", 1.0)] {
        assert!(matches!(load(bad).err(), Some(LoadError::Attribute { .. })));
    }
    for name in ["max_amps", "max_reverse_volts"] {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(load(led().with(name, bad)).is_err());
        }
    }
}
