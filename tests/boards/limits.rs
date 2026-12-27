// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a part stands: a little less than its limit is not told, a little more is, with the default and with a
//! value of the project. Nothing breaks.

use crate::golden::{assembled, library, options, us, wire};
use crate::run;
use eon_prova_engine::{limits, Circuit, ControlValue, Diagnostic, PartSpec, Simulation};

const HEAT: &str = Diagnostic::PART_OVER_POWER;
/// Pin 13 on.
const HIGH: &str = "sbi 0x04, 5\n sbi 0x05, 5\n end: rjmp end";
const IDLE: &str = "end: rjmp end";

fn simulation(program: &str, parts: &[PartSpec], wires: &[&str]) -> Simulation {
    let circuit = Circuit {
        parts: parts.to_vec(),
        connections: wires.iter().map(|w| wire(w)).collect(),
        programs: vec![("uno".into(), assembled(program))],
        ..Circuit::default()
    };
    let made = Simulation::new(&circuit, &library(), &options());
    let (simulation, notices) = made.unwrap();
    assert_eq!(notices, []);
    simulation
}

fn uno() -> PartSpec {
    PartSpec::new("uno", "arduino-uno-r3")
}

fn resistor(ohms: f64) -> PartSpec {
    PartSpec::new("r", "resistor").with("ohms", ohms)
}

/// Code, what it is and what it may be, after three frames.
fn told(simulation: &mut Simulation) -> Vec<(&'static str, f64, f64)> {
    run(simulation, us(50_000));
    let all = simulation.diagnostics().iter();
    all.map(|d| (d.what.code, d.what.values[0], d.what.values[1]))
        .collect()
}

/// The part with this limit, or as it is.
fn limited(part: PartSpec, name: &str, value: Option<f64>) -> PartSpec {
    match value {
        Some(value) => part.with(name, value),
        None => part,
    }
}

/// The default of a type's limit.
fn default(kind: &str, name: &str) -> f64 {
    let rows = limits(kind).iter();
    rows.clone().find(|r| r.attribute == name).unwrap().default
}

/// Just under says nothing; just over says it once, with both numbers.
fn check(under: &mut Simulation, over: &mut Simulation, code: &str, may: f64) {
    assert_eq!(told(under), [], "{code} {may}");
    let found = told(over);
    assert_eq!(found.len(), 1, "{code} {found:?}");
    assert_eq!((found[0].0, found[0].2), (code, may));
    let is = found[0].1 / may;
    assert!(is > 1.0 && is < 1.02, "{code}: {is}");
}

#[test]
fn a_resistor_has_a_power() {
    let across = |ohms, watts| {
        let r = limited(resistor(ohms), "max_watts", watts);
        simulation(IDLE, &[uno(), r], &["uno:5V r:1", "r:2 uno:GND.1"])
    };
    // 5 V: 25 / R. A hundred ohms get exactly a quarter of a watt.
    let quarter = default("resistor", "max_watts");
    check(
        &mut across(100.0, None),
        &mut across(99.5, None),
        HEAT,
        quarter,
    );
    let half = Some(0.5);
    check(&mut across(50.0, half), &mut across(49.8, half), HEAT, 0.5);
    let hundredth = Some(0.01);
    let mut over = across(2490.0, hundredth);
    check(&mut across(2510.0, hundredth), &mut over, HEAT, 0.01);
}

/// The whole track across 5 V: both sides carry the same current and stand the same heat per ohm.
#[test]
fn a_potentiometer_has_a_power_of_its_whole_track() {
    for kind in ["potentiometer", "slide-potentiometer"] {
        let across = |ohms: f64, watts| {
            let rv = PartSpec::new("rv", kind).with("ohms", ohms);
            let rv = limited(rv.with("position", 0.3), "max_watts", watts);
            simulation(IDLE, &[uno(), rv], &["uno:5V rv:VCC", "rv:GND uno:GND.1"])
        };
        let tenth = default(kind, "max_watts");
        for (watts, may) in [(None, tenth), (Some(0.4), 0.4)] {
            let ohms = 25.0 / may;
            assert_eq!(told(&mut across(ohms * 1.01, watts)), [], "{may}");
            let found = told(&mut across(ohms * 0.99, watts));
            assert_eq!(found.len(), 2, "{found:?}");
            for (code, is, most) in found {
                assert_eq!((code, most), (HEAT, may));
                assert!((is / may * 0.99 - 1.0).abs() < 1e-6, "{is}");
            }
        }
    }
}

/// Only the side from the supply to the wiper carries a current. What it stands is that current, wherever the
/// wiper is: the short piece has less heat and less track for it.
#[test]
fn a_side_of_a_wiper_stands_the_current_of_the_track() {
    for position in [0.0, 0.1, 0.5, 0.9, 1.0] {
        let ohms = 1000.0;
        let amps = 5.0 / (1.0 + (1.0 - position) * (ohms - 2.0));
        let turned = |watts: f64| {
            let rv = PartSpec::new("rv", "potentiometer").with("ohms", ohms);
            let rv = rv.with("position", position).with("max_watts", watts);
            let wires = ["uno:5V rv:VCC", "rv:SIG uno:GND.1"];
            simulation(IDLE, &[uno(), rv], &wires)
        };
        let heat = amps * amps * ohms;
        let mut over = turned(heat * 0.99);
        check(&mut turned(heat * 1.01), &mut over, HEAT, heat * 0.99);
        assert_eq!(over.diagnostics()[0].what.pins, [2, 1]);
    }
}

/// On for half of the time: 5 V behind 25 ohm of the pin give 110 ohm 151 mW, and 75 mW as a mean. Pin 12 has
/// no LED of the board.
#[test]
fn a_resistor_on_pwm_counts_by_its_mean_and_not_by_its_peak() {
    let always = "sbi 0x04, 4\n sbi 0x05, 4\n end: rjmp end";
    let pulses = "sbi 0x04, 4
loop:   sbi 0x05, 4\n ldi r16, 100\non: dec r16\n brne on\n nop\n nop
        cbi 0x05, 4\n ldi r16, 100\noff: dec r16\n brne off\n rjmp loop";
    let amps: f64 = 5.0 / 135.0;
    let peak = amps * amps * 110.0;
    for (program, watts) in [(pulses, peak / 2.0), (always, peak)] {
        let on = |watts: f64| {
            let parts = [uno(), resistor(110.0).with("max_watts", watts)];
            simulation(program, &parts, &["uno:12 r:1", "r:2 uno:GND.1"])
        };
        let mut over = on(watts * 0.99);
        check(&mut on(watts * 1.01), &mut over, HEAT, watts * 0.99);
    }
}

#[test]
fn an_led_has_a_current_and_a_reverse_voltage() {
    let forward = |ohms, amps| {
        let led = limited(PartSpec::new("led", "led"), "max_amps", amps);
        let wires = ["uno:5V r:1", "r:2 led:A", "led:C uno:GND.1"];
        simulation(IDLE, &[uno(), resistor(ohms), led], &wires)
    };
    let code = Diagnostic::LED_OVER_CURRENT;
    // A red one has 2 V at 20 mA, and 1.85 V at 10 mA.
    let usual = default("led", "max_amps");
    check(
        &mut forward(151.0, None),
        &mut forward(149.0, None),
        code,
        usual,
    );
    let ten = Some(0.01);
    check(
        &mut forward(320.0, ten),
        &mut forward(310.0, ten),
        code,
        0.01,
    );

    // 1 kilohm and this one to ground.
    let reverse = |ohms: f64, volts| {
        let led = limited(PartSpec::new("led", "led"), "max_reverse_volts", volts);
        let down = PartSpec::new("down", "resistor").with("ohms", ohms);
        let parts = [uno(), resistor(1000.0), down, led];
        let wires = [
            "uno:5V r:1",
            "r:2 led:C",
            "down:1 led:C",
            "down:2 uno:GND.1",
        ];
        let mut wires = wires.to_vec();
        wires.push("led:A uno:GND.2");
        simulation(IDLE, &parts, &wires)
    };
    let code = Diagnostic::REVERSED_PART;
    let usual = default("led", "max_reverse_volts");
    check(
        &mut reverse(3990.0, None),
        &mut reverse(4010.0, None),
        code,
        usual,
    );
    let half = Some(2.5);
    check(
        &mut reverse(999.0, half),
        &mut reverse(1001.0, half),
        code,
        2.5,
    );
}

#[test]
fn a_button_has_a_current_while_it_is_pressed() {
    for kind in ["pushbutton", "pushbutton-6mm"] {
        let through = |ohms, amps, pressed| {
            let button = limited(PartSpec::new("b", kind), "max_amps", amps);
            let parts = [uno(), resistor(ohms).with("max_watts", 10.0), button];
            let wires = ["uno:5V r:1", "r:2 b:1.l", "b:2.l uno:GND.1"];
            let mut simulation = simulation(IDLE, &parts, &wires);
            let control = simulation.control("b", "pressed").unwrap();
            let pressed = ControlValue::Number(pressed);
            simulation.input(control, pressed).unwrap();
            simulation
        };
        let code = Diagnostic::PART_OVER_CURRENT;
        let usual = default(kind, "max_amps");
        let mut under = through(100.0, None, 1.0);
        check(&mut under, &mut through(99.5, None, 1.0), code, usual);
        let less = Some(0.02);
        let mut under = through(250.0, less, 1.0);
        check(&mut under, &mut through(249.0, less, 1.0), code, 0.02);
        assert_eq!(told(&mut through(10.0, None, 0.0)), []);
    }
}

#[test]
fn a_pin_has_a_current_on_a_board_and_on_a_bare_chip() {
    let board = |ohms, amps| {
        let uno = limited(uno(), "max_pin_amps", amps);
        simulation(
            HIGH,
            &[uno, resistor(ohms)],
            &["uno:13 r:1", "r:2 uno:GND.1"],
        )
    };
    let chip = |ohms, amps| {
        let chip = limited(PartSpec::new("chip", "atmega328p"), "max_pin_amps", amps);
        let circuit = Circuit {
            parts: vec![uno(), chip, resistor(ohms)],
            connections: ["uno:5V chip:VCC", "uno:GND.1 chip:GND"]
                .into_iter()
                .chain(["chip:PB5 r:1", "r:2 uno:GND.1"])
                .map(wire)
                .collect(),
            programs: vec![
                ("chip".into(), assembled(HIGH)),
                ("uno".into(), assembled(IDLE)),
            ],
            ..Circuit::default()
        };
        Simulation::new(&circuit, &library(), &options()).unwrap().0
    };
    let code = Diagnostic::PIN_OVER_CURRENT;
    // 25 ohms of the pin and this.
    for kind in ["arduino-uno-r3", "atmega328p"] {
        let make = |ohms, amps| match kind {
            "atmega328p" => chip(ohms, amps),
            _ => board(ohms, amps),
        };
        let usual = default(kind, "max_pin_amps");
        check(&mut make(100.1, None), &mut make(99.9, None), code, usual);
        let less = Some(0.02);
        check(&mut make(225.1, less), &mut make(224.9, less), code, 0.02);
    }
}

/// The engine does not add up what goes through a whole chip, a supply or a strip: it only tells what they may.
#[test]
fn the_limits_of_sums_are_told_and_not_watched() {
    let parts = [
        uno()
            .with("max_5v_amps", 0.001)
            .with("max_chip_amps", 0.001),
        PartSpec::new("bb", "breadboard-mini").with("max_amps", 0.001),
        resistor(1000.0),
    ];
    let wires = ["uno:5V bb:1a", "bb:1b r:1", "r:2 uno:GND.1"];
    let mut simulation = simulation(IDLE, &parts, &wires);
    assert_eq!(told(&mut simulation), []);
    for (part, name, value) in [
        ("uno", "max_5v_amps", Some(0.001)),
        ("uno", "max_chip_amps", Some(0.001)),
        ("uno", "max_3v3_amps", Some(0.05)),
        ("bb", "max_amps", Some(0.001)),
        ("r", "max_watts", Some(0.25)),
        ("r", "max_amps", None),
    ] {
        assert_eq!(simulation.limit(part, name), value, "{part} {name}");
    }
}

/// A limit that nothing passes is in no bit of the run, and nothing breaks when one is passed.
#[test]
fn a_limit_changes_nothing_but_what_is_told() {
    let run_with = |watts: f64| {
        let parts = [uno(), resistor(220.0).with("max_watts", watts)];
        let blink = "sbi 0x04, 5\nloop: sbi 0x03, 5\n rjmp loop";
        let mut simulation = simulation(blink, &parts, &["uno:13 r:1", "r:2 uno:GND.1"]);
        let count = told(&mut simulation).len();
        let amps = simulation.element("r", 0).unwrap().amp_seconds;
        (simulation.trace_hash(), count, amps.to_bits())
    };
    let (quiet, warned) = (run_with(0.25), run_with(0.01));
    assert_eq!(quiet, run_with(f64::MAX));
    assert_eq!((quiet.1, warned.1, quiet.2), (0, 1, warned.2));
}
