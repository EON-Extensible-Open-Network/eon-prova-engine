// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! An Uno with a passive buzzer on pin 8.

use crate::golden::{assembled, library, options, us, wire};
use crate::{run, views};
use eon_prova_engine::{Circuit, LoadError, Options, PartSpec, SimTime, Simulation, Span};

/// Timer 2 in CTC mode with `compare` and the bits `prescaler`; its interrupt toggles pin 8, as `tone()` does.
/// After `toggles` of them, if that is not 0, the interrupt is off and the pin low, as after `noTone()`.
fn tone(prescaler: u8, compare: u8, toggles: u8) -> String {
    let stop = if toggles == 0 {
        String::new()
    } else {
        "dec r20\n brne out\n sts 0x70, r1\n cbi 0x05, 0".into()
    };
    format!(
        "rjmp start
        _LOC 0x1c
        sbi 0x03, 0
        {stop}
out:    reti
start:  sbi 0x04, 0
        ldi r20, {toggles}
        ldi r16, 2
        sts 0xb0, r16
        ldi r16, {compare}
        sts 0xb3, r16
        ldi r16, {prescaler}
        sts 0xb1, r16
        ldi r16, 2
        sts 0x70, r16
        sei
end:    rjmp end
"
    )
}

/// 440 Hz: 16 MHz / 128 / (2 * 142).
fn a440(toggles: u8) -> String {
    tone(5, 141, toggles)
}

const HIGH: &str = "sbi 0x04, 0\n sbi 0x05, 0\n end: rjmp end";
const STRAIGHT: [&str; 2] = ["buz:2 uno:8", "buz:1 uno:GND.1"];
const REVERSED: [&str; 2] = ["buz:1 uno:8", "buz:2 uno:GND.1"];

fn circuit(program: &str, wires: &[&str]) -> Circuit {
    Circuit {
        parts: vec![
            PartSpec::new("uno", "arduino-uno-r3"),
            PartSpec::new("buz", "buzzer"),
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

/// The frequency and whether it sounds.
fn heard(simulation: &Simulation) -> (f64, bool) {
    let views = views(simulation, "buz");
    (views[&0], views[&1] > 0.0)
}

fn ms(n: u64) -> SimTime {
    us(1_000 * n)
}

#[test]
fn a_tone_of_440_hertz_is_heard_with_the_pins_either_way_round() {
    for wires in [STRAIGHT, REVERSED] {
        let mut simulation = simulation(&circuit(&a440(0), &wires));
        for end in [100, 250, 500] {
            run(&mut simulation, ms(end));
            let (hertz, sounds) = heard(&simulation);
            assert!(sounds, "{wires:?}");
            assert!((hertz - 440.0).abs() < 4.4, "{hertz}");
        }
        assert_eq!(simulation.diagnostics(), []);
    }
}

#[test]
fn it_is_silent_a_tenth_of_a_second_after_the_tone_has_stopped() {
    // 200 toggles are 227 ms.
    let mut simulation = simulation(&circuit(&a440(200), &STRAIGHT));
    run(&mut simulation, ms(200));
    assert!(heard(&simulation).1);
    run(&mut simulation, ms(315));
    assert!(heard(&simulation).1, "the last edge is not 100 ms old");
    run(&mut simulation, ms(360));
    assert_eq!(heard(&simulation), (0.0, false));
}

#[test]
fn a_steady_voltage_is_silent_and_takes_its_current() {
    for wires in [STRAIGHT, ["buz:2 uno:5V", "buz:1 uno:GND.1"]] {
        let mut simulation = simulation(&circuit(HIGH, &wires));
        simulation.start_meters(Span::from_ms(100)).unwrap();
        run(&mut simulation, ms(300));
        assert_eq!(heard(&simulation), (0.0, false), "{wires:?}");
        let amps = simulation.element("buz", 0).unwrap().amps;
        assert!((0.0048..=0.005_000_1).contains(&amps), "{amps}");
        let meters: Vec<f64> = (0..simulation.meters().len())
            .filter(|&n| format!("{:?}", simulation.meters()[n]).contains("\"buz\""))
            .map(|n| simulation.meter(n).unwrap().amps)
            .collect();
        assert_eq!(meters.len(), 1);
        assert!((meters[0] - amps).abs() < 1e-12, "{meters:?}");
    }
}

/// Below 20 Hz and above 20 kHz.
#[test]
fn what_no_one_hears_is_not_a_tone() {
    // 16 MHz / 1024 / (2 * 256) is 30.5 Hz and is a tone; 16 MHz / 8 / (2 * 40) is 25 kHz and is not.
    for (program, hertz) in [(tone(7, 255, 0), 30.5), (tone(2, 39, 0), 0.0)] {
        let mut simulation = simulation(&circuit(&program, &STRAIGHT));
        run(&mut simulation, ms(300));
        let (found, sounds) = heard(&simulation);
        assert_eq!(sounds, hertz > 0.0, "{found}");
        assert!((found - hertz).abs() < 0.1, "{found}");
    }
    // Once a second.
    let slow = "sbi 0x04, 0\n loop: sbi 0x03, 0\n ldi r18, 82\n a: ldi r17, 0\n b: ldi r16, 0\n c: dec r16\n brne c\n dec r17\n brne b\n dec r18\n brne a\n rjmp loop";
    let mut simulation = simulation(&circuit(slow, &STRAIGHT));
    for end in [1_100, 2_100, 4_100] {
        run(&mut simulation, ms(end));
        assert_eq!(heard(&simulation), (0.0, false));
    }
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
    let buzzer = || PartSpec::new("buz", "buzzer");
    for bad in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
        let refused = load(buzzer().with("volume", bad)).err();
        assert!(
            matches!(refused, Some(LoadError::Attribute { .. })),
            "{bad}"
        );
    }
    assert!(load(buzzer().with("volume", "loud")).is_err());
    assert!(load(buzzer().with("max_amps", 0.0)).is_err());
    let (mut alone, _) = load(buzzer().with("volume", 0.0)).unwrap();
    run(&mut alone, ms(200));
    assert_eq!(heard(&alone), (0.0, false));
}
