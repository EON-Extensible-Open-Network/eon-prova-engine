// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno with a servo on pin 9, moved by the pulses of Timer 1.

use crate::golden::{assembled, library, options, us, wire};
use crate::{run, views};
use eon_prova_engine::{
    Circuit, Diagnostic, Level, LoadError, Options, PartSpec, PinRef, SimTime, Simulation, Span,
};

/// Fast PWM with ICR1 as the top on OC1A: a pulse of `compare + 1` ticks in every `top + 1`. With `stop` the
/// pin is left after about 61 ms.
fn pulses(prescaler: u8, top: u16, compare: u16, stop: bool) -> String {
    let [top_low, top_high] = top.to_le_bytes();
    let [low, high] = compare.to_le_bytes();
    let b = 0x18 | prescaler;
    let then = if stop {
        "ldi r18, 5\n a: ldi r17, 0\n b: ldi r16, 0\n c: dec r16\n brne c\n dec r17\n brne b\n \
         dec r18\n brne a\n sts 0x80, r1"
    } else {
        ""
    };
    format!(
        "sbi 0x04, 1
        ldi r16, {top_high}
        sts 0x87, r16
        ldi r16, {top_low}
        sts 0x86, r16
        ldi r16, {high}
        sts 0x89, r16
        ldi r16, {low}
        sts 0x88, r16
        ldi r16, 0x82
        sts 0x80, r16
        ldi r16, {b}
        sts 0x81, r16
        {then}
end:    rjmp end
"
    )
}

/// A pulse of this many microseconds every 20 ms: ticks of 0.5 us.
fn servo_pulses(width_us: u16, stop: bool) -> String {
    pulses(2, 39_999, 2 * width_us - 1, stop)
}

const WIRED: [&str; 3] = ["sv:PWM uno:9", "sv:V+ uno:5V", "sv:GND uno:GND.1"];

fn circuit(program: &str, wires: &[&str]) -> Circuit {
    Circuit {
        parts: vec![
            PartSpec::new("uno", "arduino-uno-r3"),
            PartSpec::new("sv", "servo"),
        ],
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

fn ms(n: u64) -> SimTime {
    us(1_000 * n)
}

/// Angle, target and whether it has power.
fn seen(simulation: &Simulation) -> (f64, f64, bool) {
    let views = views(simulation, "sv");
    (views[&0], views[&1], views[&2] > 0.0)
}

fn amps(simulation: &Simulation) -> f64 {
    simulation.element("sv", 0).unwrap().amps
}

fn degrees(width_us: f64) -> f64 {
    ((width_us - 544.0) / (2_400.0 - 544.0) * 180.0).clamp(0.0, 180.0)
}

#[test]
fn pulses_move_it_to_0_90_and_180_degrees() {
    // The pulses of 0, 90 and 180 degrees, and one beyond the last that is still taken.
    for width in [544, 1_472, 2_400, 2_500] {
        let mut simulation = simulation(&circuit(&servo_pulses(width, false), &WIRED));
        run(&mut simulation, ms(500));
        let want = degrees(f64::from(width));
        let (angle, target, powered) = seen(&simulation);
        assert!((target - want).abs() < 0.1, "{width} {target}");
        assert_eq!((angle.to_bits(), powered), (target.to_bits(), true));
        assert!((amps(&simulation) - 0.01).abs() < 1e-9);
        assert_eq!(simulation.diagnostics(), []);
    }
}

#[test]
fn it_is_half_way_at_half_the_time_and_stays_without_pulses() {
    // The pulses stop after 61 ms, long before it is there.
    let mut simulation = simulation(&circuit(&servo_pulses(1_472, true), &WIRED));
    let probe = simulation.probe(&PinRef::new("uno", "9"), 100).unwrap();
    simulation.start_meters(Span::from_secs(1)).unwrap();
    run(&mut simulation, ms(50));
    let mut edges = Vec::new();
    simulation.edges(probe, 0, &mut edges);
    // The first pulse has none before it: the horn starts at the end of the second.
    let falls = edges.iter().filter(|e| e.level == Level::Low);
    let began = falls.map(|e| e.at.ps()).nth(1).unwrap() as f64 / 1e12;
    let half = began + 0.075;
    run(&mut simulation, SimTime::from_ps((half * 1e12) as u64));
    assert!((amps(&simulation) - 0.15).abs() < 1e-9);
    // The view is that of the last closing, at most 10 ms older still.
    let closed = (half * 60.0).floor() / 60.0;
    let (angle, target, _) = seen(&simulation);
    assert!((target - 90.0).abs() < 0.1, "{target}");
    let (least, most) = ((closed - began - 0.01) * 600.0, (closed - began) * 600.0);
    assert!(
        angle >= least - 0.01 && angle <= most + 0.01,
        "{least} {angle} {most}"
    );
    // There after 150 ms, and it takes its standing current again.
    run(
        &mut simulation,
        SimTime::from_ps(((began + 0.149) * 1e12) as u64),
    );
    assert!((amps(&simulation) - 0.15).abs() < 1e-9);
    run(
        &mut simulation,
        SimTime::from_ps(((began + 0.151) * 1e12) as u64),
    );
    assert!((amps(&simulation) - 0.01).abs() < 1e-9);
    run(&mut simulation, ms(1_000));
    let (angle, target, _) = seen(&simulation);
    assert_eq!(angle.to_bits(), target.to_bits());
    assert!((angle - 90.0).abs() < 0.1, "{angle}");
    // Its meter: 10 mA for a second, and 140 mA more for the 150 ms of the way.
    let meter = (0..simulation.meters().len())
        .find(|&n| format!("{:?}", simulation.meters()[n]).contains("\"sv\""))
        .unwrap();
    let coulombs = simulation.meter(meter).unwrap().total.coulombs;
    assert!((coulombs - (0.01 + 0.14 * 0.15)).abs() < 1e-4, "{coulombs}");
}

#[test]
fn pulses_that_are_none_move_nothing() {
    // 0.3 ms, 3 ms, and 1.472 ms every 150 ms (ticks of 4 us).
    let programs = [
        servo_pulses(300, false),
        servo_pulses(3_000, false),
        pulses(3, 37_499, 367, false),
    ];
    for program in programs {
        let mut simulation = simulation(&circuit(&program, &WIRED));
        run(&mut simulation, ms(700));
        assert_eq!(seen(&simulation), (0.0, 0.0, true));
        assert!((amps(&simulation) - 0.01).abs() < 1e-9);
    }
}

#[test]
fn without_its_supply_it_stands() {
    for supply in ["sv:V+ uno:3.3V", "sv:GND uno:GND.2"] {
        let wires = ["sv:PWM uno:9", supply, "sv:GND uno:GND.1"];
        let mut simulation = simulation(&circuit(&servo_pulses(1_472, false), &wires));
        run(&mut simulation, ms(500));
        assert_eq!(seen(&simulation), (0.0, 0.0, false), "{supply}");
    }
}

/// An output pin cannot give what a turning servo takes: the supply breaks down again and again. Nothing hangs.
#[test]
fn a_supply_that_breaks_down_is_told_and_hangs_nothing() {
    let program = format!("sbi 0x04, 0\n sbi 0x05, 0\n {}", servo_pulses(1_472, false));
    let wires = ["sv:PWM uno:9", "sv:V+ uno:8", "sv:GND uno:GND.1"];
    let mut simulation = simulation(&circuit(&program, &wires));
    run(&mut simulation, ms(1_000));
    assert!(seen(&simulation).0 < 1.0);
    let told = simulation.diagnostics().iter();
    let mut codes = told.map(|d| d.what.code);
    assert!(codes.any(|code| code == Diagnostic::PIN_OVER_CURRENT));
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
    let servo = || PartSpec::new("sv", "servo");
    for name in ["horn", "horn_color"] {
        let refused = load(servo().with(name, f64::NAN)).err();
        assert!(
            matches!(refused, Some(LoadError::Attribute { .. })),
            "{name}"
        );
    }
    let (mut alone, _) = load(servo().with("horn", "cross")).unwrap();
    run(&mut alone, ms(200));
    assert_eq!(seen(&alone), (0.0, 0.0, false));
}
