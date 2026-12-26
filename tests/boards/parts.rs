// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno with a resistor and an LED on a breadboard, the three breadboards, and `unsupported`.

use crate::golden::{assembled, library, options, us, wire};
use crate::{run, Simulation};
use eon_prova_engine::{
    Circuit, Diagnostic, Held, LoadError, Notice, PartSpec, PinRef, SimTime, Span,
};

const HIGH: &str = "sbi 0x04, 5\n sbi 0x05, 5\n loop: rjmp loop";
const TOGGLE: &str = "sbi 0x04, 5\n loop: sbi 0x03, 5\n rjmp loop";
/// ngspice: name, volts at the pin, amperes through the LED (parts.py).
const NGSPICE: &str = include_str!("parts.txt");

fn spice(name: &str) -> (f64, f64) {
    let mut lines = NGSPICE
        .lines()
        .map(|line| line.split(' ').collect::<Vec<_>>());
    let found = lines.find(|words| words[0] == name).unwrap();
    (found[1].parse().unwrap(), found[2].parse().unwrap())
}

fn near(found: f64, right: f64, within: f64) {
    assert!(
        (found - right).abs() <= within * right.abs(),
        "{found} is not {right}"
    );
}

fn ms(n: u64) -> SimTime {
    SimTime::ZERO.after(Span::from_ms(n))
}

fn at(text: &str) -> PinRef {
    let (part, pin) = text.split_once(':').unwrap();
    PinRef::new(part, pin)
}

/// Pin 13 over a half breadboard to a resistor, if there is one, an LED and ground.
fn blink(color: &str, ohms: Option<f64>, program: &str) -> Circuit {
    let mut parts = vec![
        PartSpec::new("uno", "arduino-uno-r3"),
        PartSpec::new("bb1", "breadboard-half"),
        PartSpec::new("led1", "led").with("color", color),
    ];
    let mut wires = vec!["bb1:10a uno:13", "bb1:16d led1:C", "bb1:16e uno:GND.1"];
    if let Some(ohms) = ohms {
        parts.push(PartSpec::new("r1", "resistor").with("ohms", ohms));
        wires.extend(["bb1:10b r1:1", "bb1:15b r1:2", "bb1:15d led1:A"]);
    } else {
        wires.extend(["bb1:10d led1:A"]);
    }
    Circuit {
        parts,
        connections: wires.into_iter().map(wire).collect(),
        programs: vec![("uno".into(), assembled(program))],
        ..Circuit::default()
    }
}

fn simulation(circuit: &Circuit) -> Simulation {
    Simulation::new(circuit, &library(), &options()).unwrap().0
}

/// Code, the two numbers, in the order of their first times.
fn raised(simulation: &Simulation) -> Vec<(&'static str, f64, f64)> {
    let all = simulation.diagnostics().iter();
    all.map(|d| (d.what.code, d.what.values[0], d.what.values[1]))
        .collect()
}

#[test]
fn a_resistor_and_an_led_give_the_numbers_of_the_design() {
    let mut simulation = simulation(&blink("red", Some(220.0), HIGH));
    let probe = simulation.probe(&at("uno:13"), 8).unwrap();
    run(&mut simulation, ms(50));
    let mut edges = Vec::new();
    simulation.edges(probe, 0, &mut edges);
    let on = edges.last().unwrap().at.ps() as f64 / 1e12;
    let (volts, amps) = spice("red-220");
    let node = simulation.pin(&at("uno:13")).unwrap();
    assert_eq!(node.held, Held::Firmly);
    // Design 14 (a).
    near(node.volts, 4.68, 0.01);
    near(node.volts, volts, 1e-4);
    let led = simulation.element("led1", 0).unwrap();
    near(led.amps, 0.0127, 0.01);
    near(led.amps, amps, 1e-4);
    near(simulation.element("r1", 0).unwrap().amps, led.amps, 1e-9);
    // It has been on since the only edge of the pin.
    near(led.amp_seconds, led.amps * (0.05 - on), 1e-9);
    assert_eq!(led.at, ms(50));

    // Holes of one strip are the same net, and the board's pin is on it.
    for hole in ["bb1:10a", "bb1:10e", "r1:1", "uno/mcu:PB5"] {
        assert_eq!(simulation.pin(&at(hole)).unwrap().net, node.net, "{hole}");
    }
    assert_ne!(simulation.pin(&at("bb1:10f")).unwrap().net, node.net);
    assert_eq!(simulation.pin(&at("uno:none")), None);

    let pin = |name: &str| simulation.pin_amps(&at(name)).unwrap();
    near(pin("uno:13"), led.amps, 1e-4);
    near(pin("r1:1"), -led.amps, 1e-9);
    near(pin("led1:C"), led.amps, 1e-9);
    for ground in ["uno:GND.1", "uno:GND.2", "uno:GND.3"] {
        near(pin(ground), -led.amps, 1e-9);
    }
    assert!(pin("bb1:10a").abs() <= 0.0);
    for unused in ["uno:5V", "uno:3.3V", "uno:12"] {
        assert!(pin(unused).abs() < 1e-12, "{unused}");
    }
    assert_eq!(raised(&simulation), []);
}

#[test]
fn the_other_names_of_a_pin_are_the_same_pin() {
    let main = blink("red", Some(220.0), TOGGLE);
    let mut other = main.clone();
    other.connections[0] = wire("bb1:10a uno:D13");
    other.connections[2] = wire("bb1:16e uno:GND");
    let mut both = [main, other].map(|c| simulation(&c));
    let [main, other] = &mut both;
    let probes = [
        main.probe(&at("uno:13"), 8).unwrap(),
        other.probe(&at("uno:D13"), 8).unwrap(),
    ];
    run(main, us(10));
    run(other, us(10));
    assert_eq!(main.trace_hash(), other.trace_hash());
    let mut edges = [Vec::new(), Vec::new()];
    main.edges(probes[0], 0, &mut edges[0]);
    other.edges(probes[1], 0, &mut edges[1]);
    assert!(!edges[0].is_empty());
    assert_eq!(edges[0], edges[1]);
    for (name, alias) in [
        ("uno:13", "uno:D13"),
        ("uno:0", "uno:D0"),
        ("uno:GND.1", "uno:GND"),
        ("uno:A4", "uno:SDA"),
        ("uno:A5", "uno:SCL"),
    ] {
        assert!(other.pin(&at(name)).is_some(), "{name}");
        assert_eq!(other.pin(&at(alias)), other.pin(&at(name)), "{alias}");
        assert_eq!(
            other.pin_amps(&at(alias)),
            other.pin_amps(&at(name)),
            "{alias}"
        );
    }
    for none in ["uno:D14", "bb1:D13", "uno/mcu:D13"] {
        assert_eq!(other.pin(&at(none)), None, "{none}");
    }
}

#[test]
fn a_supply_header_gives_what_the_parts_take() {
    let mut circuit = blink("red", Some(220.0), HIGH);
    circuit.connections[0] = wire("bb1:10a uno:5V");
    let mut simulation = simulation(&circuit);
    run(&mut simulation, ms(1));
    let amps = simulation.element("led1", 0).unwrap().amps;
    assert!(amps > 0.01);
    near(simulation.pin_amps(&at("uno:5V")).unwrap(), amps, 1e-9);
    near(simulation.pin_amps(&at("uno:GND.1")).unwrap(), -amps, 1e-9);
}

#[test]
fn without_the_resistor_the_led_and_the_pin_are_over_their_limits() {
    let mut simulation = simulation(&blink("red", None, HIGH));
    run(&mut simulation, ms(50));
    let (_, amps) = spice("red-bare");
    let found = raised(&simulation);
    let codes: Vec<_> = found.iter().map(|d| d.0).collect();
    assert_eq!(
        codes,
        [Diagnostic::PIN_OVER_CURRENT, Diagnostic::LED_OVER_CURRENT]
    );
    near(found[0].1, amps, 1e-4);
    assert_eq!((found[0].2, found[1].2), (0.04, 0.02));
    near(found[1].1, amps, 1e-4);
}

#[test]
fn a_hundred_and_fifty_ohm_stay_below_twenty_milliamperes() {
    let mut simulation = simulation(&blink("red", Some(150.0), HIGH));
    run(&mut simulation, ms(50));
    let led = simulation.element("led1", 0).unwrap();
    assert!(led.amps < 0.02);
    near(led.amps, spice("red-150").1, 1e-4);
    assert_eq!(raised(&simulation), []);
}

#[test]
fn a_pin_wired_to_ground_is_over_its_limit() {
    let circuit = Circuit {
        parts: vec![PartSpec::new("uno", "arduino-uno-r3")],
        connections: vec![wire("uno:13 uno:GND.1")],
        programs: vec![("uno".into(), assembled(HIGH))],
        ..Circuit::default()
    };
    let mut simulation = simulation(&circuit);
    run(&mut simulation, ms(1));
    let found = raised(&simulation);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].0, found[0].2),
        (Diagnostic::PIN_OVER_CURRENT, 0.04)
    );
    near(found[0].1, 0.2, 1e-9);
    near(simulation.pin_amps(&at("uno:13")).unwrap(), 0.2, 1e-9);
    near(simulation.pin_amps(&at("uno:GND.1")).unwrap(), -0.2, 1e-9);
}

#[test]
fn an_led_has_the_voltage_of_its_colour_and_conducts_one_way() {
    let colors = [
        ("red", 2.0),
        ("yellow", 2.1),
        ("green", 2.2),
        ("blue", 3.0),
        ("white", 3.0),
    ];
    for (color, volts) in colors {
        // 20 mA through 25 ohm of the pin and this.
        let ohms = (5.0 - volts) / 0.02 - 25.0;
        let mut simulation = simulation(&blink(color, Some(ohms), HIGH));
        run(&mut simulation, us(10));
        near(simulation.element("led1", 0).unwrap().amps, 0.02, 1e-3);
    }
    let mut blue = simulation(&blink("blue", Some(220.0), HIGH));
    run(&mut blue, us(10));
    near(
        blue.element("led1", 0).unwrap().amps,
        spice("blue-220").1,
        1e-4,
    );

    let mut reversed = blink("red", Some(220.0), HIGH);
    reversed.connections.retain(|w| w.1.part != "led1");
    reversed
        .connections
        .extend([wire("bb1:15d led1:C"), wire("bb1:16d led1:A")]);
    let mut simulation = simulation(&reversed);
    run(&mut simulation, ms(50));
    assert!(simulation.element("led1", 0).unwrap().amps.abs() < 1e-9);
    let found = raised(&simulation);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].0, found[0].2), (Diagnostic::REVERSED_PART, 4.0));
    // The LED beside pin 13 takes 5 uA through the 25 ohm of the pin.
    near(found[0].1, 5.0, 1e-4);
}

#[test]
fn a_reversed_led_is_said_once_and_a_right_one_never() {
    let blinking = "sbi 0x04, 5\n loop: sbi 0x03, 5\n rjmp loop";
    for color in ["red", "blue"] {
        for ohms in [Some(220.0), None] {
            let mut right = blink(color, ohms, blinking);
            let mut reversed = right.clone();
            reversed.connections.retain(|w| w.1.part != "led1");
            let wires = match ohms {
                Some(_) => ["bb1:15d led1:C", "bb1:16d led1:A"],
                None => ["bb1:10d led1:C", "bb1:16d led1:A"],
            };
            reversed.connections.extend(wires.map(wire));
            // Two back to back, between the same two holes.
            let mut pair = right.clone();
            pair.parts
                .push(PartSpec::new("led2", "led").with("color", color));
            let wires = match ohms {
                Some(_) => ["bb1:15c led2:C", "bb1:16c led2:A"],
                None => ["bb1:10c led2:C", "bb1:16c led2:A"],
            };
            pair.connections.extend(wires.map(wire));
            let told = |circuit: &Circuit| {
                let mut simulation = simulation(circuit);
                run(&mut simulation, ms(40));
                let all = simulation.diagnostics().iter();
                all.filter(|d| d.what.code == Diagnostic::REVERSED_PART)
                    .count()
            };
            assert_eq!(told(&right), 0, "{color} {ohms:?}");
            assert_eq!(told(&pair), 0, "pair {color} {ohms:?}");
            assert_eq!(told(&reversed), 1, "reversed {color} {ohms:?}");
            // Between pin 13 and 5 V it conducts while the pin is low.
            right.connections[2] = wire("bb1:16e uno:5V");
            right.connections.retain(|w| w.1.part != "led1");
            let wires = match ohms {
                Some(_) => ["bb1:15d led1:C", "bb1:16d led1:A"],
                None => ["bb1:10d led1:C", "bb1:16d led1:A"],
            };
            right.connections.extend(wires.map(wire));
            assert_eq!(told(&right), 0, "active low {color} {ohms:?}");
        }
    }
}

#[test]
fn an_odd_colour_is_a_near_one_and_said_so() {
    let long = format!("\u{1b}[2J{}", "x".repeat(10_000));
    let shown = format!("\u{fffd}[2J{}", "x".repeat(60));
    let cases = [
        ("orange", "yellow", "orange"),
        ("limegreen", "green", "limegreen"),
        ("Purple", "blue", "Purple"),
        ("#ff8800", "red", "#ff8800"),
        ("", "red", ""),
        (&long, "red", &shown),
    ];
    for (color, used, given) in cases {
        let circuit = blink(color, Some(220.0), HIGH);
        let (mut odd, notices) = Simulation::new(&circuit, &library(), &options()).unwrap();
        let notice = Notice::UnknownColor {
            part: "led1".into(),
            given: given.into(),
            used,
        };
        assert_eq!(notices, [notice], "{color}");
        let mut same = simulation(&blink(used, Some(220.0), HIGH));
        run(&mut odd, us(10));
        run(&mut same, us(10));
        assert_eq!(odd.element("led1", 0), same.element("led1", 0), "{color}");
    }
    // The case of a name says nothing.
    let circuit = blink("Red", Some(220.0), HIGH);
    let (_, notices) = Simulation::new(&circuit, &library(), &options()).unwrap();
    assert_eq!(notices, []);
    let mut number = blink("red", Some(220.0), HIGH);
    number.parts[2] = PartSpec::new("led1", "led").with("color", 3.0);
    let refused = Simulation::new(&number, &library(), &options()).err();
    let (part, name) = ("led1".into(), "color".into());
    assert_eq!(refused, Some(LoadError::Attribute { part, name }));
}

#[test]
fn a_run_with_an_island_has_the_hash_of_every_machine() {
    let hash = crate::golden::island_run();
    assert_eq!(hash, crate::golden::ISLAND_HASH, "{hash:#018x}");
}

#[test]
fn a_hundred_runs_of_it_have_one_hash() {
    let circuit = blink("red", Some(220.0), TOGGLE);
    let hash = |_| {
        let mut simulation = simulation(&circuit);
        run(&mut simulation, us(200));
        simulation.trace_hash()
    };
    let first = hash(0);
    assert!((1..100).all(|n| hash(n) == first));
}

/// The strips of a board by the rule of the file format: columns of five, and each rail.
fn strips(columns: u32, rail: u32) -> Vec<Vec<String>> {
    let mut strips = Vec::new();
    for column in 1..=columns {
        for rows in ["abcde", "fghij"] {
            strips.push(rows.chars().map(|row| format!("{column}{row}")).collect());
        }
    }
    let rails = ["tp", "tn", "bp", "bn"].iter().filter(|_| rail > 0);
    strips.extend(rails.map(|name| (1..=rail).map(|n| format!("{name}.{n}")).collect()));
    strips
}

#[test]
fn every_hole_of_a_breadboard_is_in_its_strip() {
    let boards = [
        ("breadboard-half", 30, 25, 400),
        ("breadboard-full", 63, 50, 830),
        ("breadboard-mini", 17, 0, 170),
    ];
    for (kind, columns, rail, holes) in boards {
        let circuit = Circuit {
            parts: vec![PartSpec::new("bb", kind)],
            ..Circuit::default()
        };
        let simulation = simulation(&circuit);
        let strips = strips(columns, rail);
        assert_eq!(strips.iter().map(Vec::len).sum::<usize>(), holes, "{kind}");
        let mut nets = std::collections::BTreeSet::new();
        for strip in &strips {
            let net = |hole: &String| simulation.pin(&PinRef::new("bb", hole)).unwrap().net;
            let first = net(&strip[0]);
            assert!(strip.iter().all(|hole| net(hole) == first), "{strip:?}");
            assert!(nets.insert(first), "{strip:?}");
        }
        let (column, end) = (columns + 1, rail + 1);
        for absent in [
            format!("{column}a"),
            "0a".into(),
            "1k".into(),
            format!("tp.{end}"),
            "tp.0".into(),
        ] {
            assert_eq!(
                simulation.pin(&PinRef::new("bb", &absent)),
                None,
                "{kind} {absent}"
            );
        }
    }
}

#[test]
fn an_unsupported_part_keeps_its_wires() {
    let circuit = Circuit {
        parts: vec![
            PartSpec::new("uno", "arduino-uno-r3"),
            PartSpec::new("x", "unsupported").with("anything", 1.0),
        ],
        connections: vec![wire("uno:13 x:SIG"), wire("x:OTHER x:SIG")],
        ..Circuit::default()
    };
    let (simulation, notices) = Simulation::new(&circuit, &library(), &options()).unwrap();
    assert_eq!(notices, [Notice::Unsupported { part: "x".into() }]);
    let net = |pin| simulation.pin(&at(pin)).unwrap().net;
    assert_eq!(net("x:SIG"), net("uno:13"));
    assert_eq!(net("x:OTHER"), net("uno:13"));
    assert_eq!(simulation.pin_amps(&at("x:SIG")), Some(0.0));

    let mut unknown = circuit;
    unknown.parts[1].kind = "flux-capacitor".into();
    let refused = Simulation::new(&unknown, &library(), &options()).err();
    let (part, kind) = ("x".into(), "flux-capacitor".into());
    assert_eq!(refused, Some(LoadError::UnknownType { part, kind }));
}
