// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno with a push button.

use crate::golden::{assembled, library, options, us, wire};
use crate::run;
use eon_prova_engine::{
    Circuit, ControlValue, Diagnostic, InputError, LoadError, Notice, PartSpec, PinRef, SimTime,
    Simulation,
};

/// Pin 2 with its pull-up; pin 13 is what pin 2 reads.
const PULLED: &str = "sbi 0x04, 5\n sbi 0x0b, 2\n loop: sbic 0x09, 2\n sbi 0x05, 5\n sbis 0x09, 2\n cbi 0x05, 5\n rjmp loop";
/// The same without the pull-up.
const BARE: &str =
    "sbi 0x04, 5\n loop: sbic 0x09, 2\n sbi 0x05, 5\n sbis 0x09, 2\n cbi 0x05, 5\n rjmp loop";
const HIGH: &str = "sbi 0x04, 5\n sbi 0x05, 5\n loop: rjmp loop";

fn circuit(program: &str, parts: Vec<PartSpec>, wires: &[&str]) -> Circuit {
    let mut all = vec![
        PartSpec::new("uno", "arduino-uno-r3"),
        PartSpec::new("btn", "pushbutton-6mm"),
    ];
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

fn press(simulation: &mut Simulation, pressed: bool) -> SimTime {
    let control = simulation.control("btn", "pressed").unwrap();
    let value = ControlValue::Number(f64::from(u8::from(pressed)));
    simulation.input(control, value).unwrap()
}

fn high(simulation: &Simulation, pin: &str) -> bool {
    let (part, pin) = pin.split_once(':').unwrap();
    simulation.pin(&PinRef::new(part, pin)).unwrap().volts > 2.5
}

fn codes(simulation: &Simulation) -> Vec<&'static str> {
    simulation
        .diagnostics()
        .iter()
        .map(|d| d.what.code)
        .collect()
}

#[test]
fn a_pull_up_reads_low_while_pressed() {
    let mut simulation = simulation(&circuit(
        PULLED,
        vec![],
        &["uno:2 btn:1.r", "btn:2.r uno:GND.1"],
    ));
    for (turn, pressed) in [false, true, false, true].into_iter().enumerate() {
        press(&mut simulation, pressed);
        run(&mut simulation, us(20_000 * (turn as u64 + 1)));
        assert_eq!(high(&simulation, "uno:13"), !pressed, "turn {turn}");
        assert_eq!(high(&simulation, "uno:2"), !pressed, "turn {turn}");
    }
    assert_eq!(codes(&simulation), [""; 0]);
}

#[test]
fn an_external_pull_down_reads_high_while_pressed() {
    let r = PartSpec::new("r", "resistor").with("ohms", 10_000.0);
    let wires = [
        "uno:5V btn:1.l",
        "btn:2.l uno:2",
        "uno:2 r:1",
        "r:2 uno:GND.1",
    ];
    let mut simulation = simulation(&circuit(BARE, vec![r], &wires));
    for (turn, pressed) in [false, true, false].into_iter().enumerate() {
        press(&mut simulation, pressed);
        run(&mut simulation, us(20_000 * (turn as u64 + 1)));
        assert_eq!(high(&simulation, "uno:13"), pressed, "turn {turn}");
    }
    assert_eq!(codes(&simulation), [""; 0]);
}

#[test]
fn an_open_button_leaves_the_pin_floating() {
    let mut simulation = simulation(&circuit(
        BARE,
        vec![],
        &["uno:2 btn:1.l", "btn:2.l uno:GND.1"],
    ));
    run(&mut simulation, us(40_000));
    assert_eq!(codes(&simulation), [Diagnostic::FLOATING_INPUT]);
}

#[test]
fn a_button_switches_the_led_and_its_current_reaches_the_headers() {
    let parts = vec![
        PartSpec::new("r", "resistor").with("ohms", 220.0),
        PartSpec::new("led", "led"),
    ];
    // Only the legs on the right are wired: the switch ends at those on the left.
    let wires = [
        "uno:13 btn:1.r",
        "btn:2.r r:1",
        "r:2 led:A",
        "led:C uno:GND.1",
    ];
    let mut simulation = simulation(&circuit(HIGH, parts, &wires));
    for (turn, pressed) in [false, true, false].into_iter().enumerate() {
        let at = press(&mut simulation, pressed);
        run(&mut simulation, us(1000 * (turn as u64 + 1)));
        assert!(at < us(1000 * (turn as u64 + 1)));
        let amps = simulation.element("led", 0).unwrap().amps;
        let through = simulation.element("btn", 0).unwrap().amps;
        let header = simulation.pin_amps(&PinRef::new("uno", "GND.1")).unwrap();
        if pressed {
            assert!((0.012..0.013).contains(&amps), "{amps}");
            assert!((through - amps).abs() < 1e-9);
            assert!((header + amps).abs() < 1e-9, "{header}");
        } else {
            assert!(amps.abs() < 1e-9 && through.abs() < 1e-9 && header.abs() < 1e-9);
        }
    }
}

#[test]
fn the_ground_header_counts_a_leg_that_no_wire_names() {
    let r = PartSpec::new("r", "resistor").with("ohms", 1000.0);
    // The current leaves the button at `2.l`, and the wire to ground is on `2.r`.
    let wires = ["uno:5V r:1", "r:2 btn:1.l", "btn:2.r uno:GND.1"];
    let mut simulation = simulation(&circuit(HIGH, vec![r], &wires));
    press(&mut simulation, true);
    run(&mut simulation, us(100));
    let amps = simulation.element("btn", 0).unwrap().amps;
    let header = simulation.pin_amps(&PinRef::new("uno", "GND.1")).unwrap();
    assert!((amps - 0.005).abs() < 1e-5, "{amps}");
    assert!((header + amps).abs() < 1e-9, "{header}");
}

/// Pressed and released in one instant, then pressed twice in one, and released later.
fn played() -> Simulation {
    let mut simulation = simulation(&circuit(
        PULLED,
        vec![],
        &["uno:2 btn:1.l", "btn:2.l uno:GND.1"],
    ));
    run(&mut simulation, us(100));
    let first = press(&mut simulation, true);
    assert_eq!(press(&mut simulation, false), first);
    run(&mut simulation, us(200));
    assert!(
        high(&simulation, "uno:13"),
        "the last word of an instant counts"
    );
    let second = press(&mut simulation, true);
    assert_eq!(press(&mut simulation, true), second);
    run(&mut simulation, us(300));
    assert!(!high(&simulation, "uno:13"));
    press(&mut simulation, false);
    run(&mut simulation, us(400));
    assert!(high(&simulation, "uno:13"));
    simulation
}

#[test]
fn presses_give_one_hash_and_replay_from_the_recording() {
    let first = played();
    for _ in 1..100 {
        assert_eq!(played().trace_hash(), first.trace_hash());
    }
    let mut replay = simulation(&circuit(
        PULLED,
        vec![],
        &["uno:2 btn:1.l", "btn:2.l uno:GND.1"],
    ));
    for event in first.recording() {
        replay.input_at(event.clone()).unwrap();
    }
    run(&mut replay, us(400));
    assert_eq!(replay.trace_hash(), first.trace_hash());
}

#[test]
fn hostile_attributes_and_values_are_refused_or_said() {
    let load = |part: PartSpec| {
        let circuit = Circuit {
            parts: vec![part],
            ..Circuit::default()
        };
        Simulation::new(&circuit, &library(), &options())
    };
    let button = || PartSpec::new("btn", "pushbutton");
    for (name, part) in [
        ("color", button().with("color", 1.0)),
        ("key", button().with("key", 1.0)),
        ("bounce", button().with("bounce", "yes")),
        ("bounce", button().with("bounce", 2.0)),
        ("bounce", button().with("bounce", f64::NAN)),
        ("color", button().with("color", "red").with("color", "red")),
    ] {
        let wrong = LoadError::Attribute {
            part: "btn".into(),
            name: name.into(),
        };
        assert_eq!(load(part).err(), Some(wrong), "{name}");
    }
    let taken = button()
        .with("color", "a".repeat(10_000).as_str())
        .with("key", "\u{0}")
        .with("bounce", 1.0);
    assert_eq!(load(taken).unwrap().1, []);
    let (mut simulation, notices) = load(button().with("ohms", 1.0)).unwrap();
    let (part, name) = ("btn".into(), "ohms".into());
    assert_eq!(notices, [Notice::UnknownAttribute { part, name }]);
    let control = simulation.control("btn", "pressed").unwrap();
    let nan = simulation.input(control, ControlValue::Number(f64::NAN));
    assert_eq!(nan, Err(InputError::Number));
    simulation
        .input(control, ControlValue::Bytes(vec![1; 100]))
        .unwrap();
    simulation
        .input(control, ControlValue::Number(-1e300))
        .unwrap();
    run(&mut simulation, us(100));
}
