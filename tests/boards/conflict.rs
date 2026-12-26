// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Two outputs that drive against each other. A pin of the `ATmega328P` has 25 ohms and stands 40 mA. Pins 8,
//! 9 and 10 are PB0, PB1 and PB2, numbers 0 to 2 of the chip and bits of DDRB (0x04) and PORTB (0x05).

use crate::golden::{load, unos, us};
use crate::run;
use eon_prova_engine::{
    Circuit, Diagnostic, Options, PartSpec, PinRef, Severity, Simulation, TraceMode,
};

/// Code, part, pins, the pin of another part, how often, and the two numbers in mA.
type Found = (
    &'static str,
    String,
    Vec<u16>,
    Option<(String, u16)>,
    u64,
    [i64; 2],
);

fn raised(simulation: &Simulation) -> Vec<Found> {
    let name = |part| simulation.id_of(part).to_owned();
    let all = simulation.diagnostics().iter().map(|d| {
        assert_eq!(d.what.severity, Severity::Error);
        let milli = |n: usize| (d.what.values[n] * 1e3).round() as i64;
        let other = d.what.other.map(|(part, pin)| (name(part), pin));
        let pins = d.what.pins.clone();
        let values = [milli(0), milli(1)];
        (d.what.code, name(d.part), pins, other, d.count, values)
    });
    all.collect()
}

fn between(a: u16, b: u16, count: u64, milliamperes: i64) -> Found {
    let part = "uno/mcu".to_owned();
    let values = [milliamperes, 40];
    let code = Diagnostic::OUTPUT_CONFLICT;
    (code, part, vec![a, b], None, count, values)
}

fn told(circuit: &Circuit) -> Vec<Found> {
    let options = Options {
        trace: TraceMode::Hash,
        ..Options::default()
    };
    let mut simulation = load(circuit, &options);
    run(&mut simulation, us(1_000));
    raised(&simulation)
}

/// Writes these values to DDRB or PORTB one after the other, two cycles each, and then rests.
fn program(writes: &[(&str, u8)]) -> String {
    let write = |(register, value): &(&str, u8)| {
        let address = if *register == "DDRB" { 0x04 } else { 0x05 };
        format!("ldi r16, {value}\n out {address}, r16")
    };
    let mut lines: Vec<String> = writes.iter().map(write).collect();
    lines.push("end: rjmp end".into());
    lines.join("\n")
}

fn uno(writes: &[(&str, u8)], wires: &[&str]) -> Circuit {
    unos(&[("uno", &program(writes))], wires)
}

#[test]
fn high_against_low_is_said_once_with_both_pins() {
    let circuit = uno(&[("PORTB", 1), ("DDRB", 3)], &["uno:8 uno:9"]);
    // 5 V over 25 + 25 ohms.
    assert_eq!(told(&circuit), [between(0, 1, 1, 100)]);
}

#[test]
fn a_third_pin_that_reads_or_lets_go_changes_nothing() {
    let wires = ["uno:8 uno:9", "uno:9 uno:10"];
    // Pin 10 reads. It has no pull-up, or one of 35 kilohms, which is far less than 1 mA.
    for port in [0b001, 0b101] {
        let circuit = uno(&[("PORTB", port), ("DDRB", 0b011)], &wires);
        assert_eq!(told(&circuit), [between(0, 1, 1, 100)]);
    }
    // Pin 9 lets go, and then pulls down again.
    let writes = [
        ("PORTB", 0b001),
        ("DDRB", 0b011),
        ("DDRB", 0b001),
        ("DDRB", 0b011),
    ];
    assert_eq!(told(&uno(&writes, &wires)), [between(0, 1, 2, 100)]);
}

#[test]
fn a_third_output_that_joins_in_is_said_too() {
    let wires = ["uno:8 uno:9", "uno:9 uno:10"];
    let circuit = uno(&[("PORTB", 0b101), ("DDRB", 0b111)], &wires);
    // 8 and 10 high, 9 low: 12.5 + 25 ohms, so 133 mA into pin 9 and half of it out of each other pin.
    let mut found = told(&circuit);
    assert_eq!(found.remove(0), between(0, 1, 1, 133));
    let over = Diagnostic::PIN_OVER_CURRENT;
    let ten = (over, "uno/mcu".to_owned(), vec![2], None, 1, [67, 40]);
    assert_eq!(found, [ten]);
}

#[test]
fn what_else_hangs_on_the_net_changes_only_the_number() {
    let mut circuit = uno(
        &[("PORTB", 1), ("DDRB", 3)],
        &["uno:8 uno:9", "uno:9 r1:1", "r1:2 uno:GND"],
    );
    circuit
        .parts
        .push(PartSpec::new("r1", "resistor").with("ohms", 100.0));
    // The net is at 5 * 40 / (40 + 40 + 10) = 2.222 V: 111 mA from pin 8, of which 89 go into pin 9.
    assert_eq!(told(&circuit), [between(0, 1, 1, 89)]);
}

#[test]
fn the_same_level_a_resistor_and_a_pull_up_are_no_conflict() {
    let joined = ["uno:8 uno:9"];
    for writes in [
        [("PORTB", 0), ("DDRB", 3)],
        [("PORTB", 3), ("DDRB", 3)],
        // The pull-up of pin 8 against pin 9.
        [("PORTB", 1), ("DDRB", 2)],
    ] {
        assert_eq!(told(&uno(&writes, &joined)), [], "{writes:?}");
    }
    // 5 V over 270 ohms: 18.5 mA.
    let mut circuit = uno(&[("PORTB", 1), ("DDRB", 3)], &["uno:8 r1:1", "r1:2 uno:9"]);
    circuit
        .parts
        .push(PartSpec::new("r1", "resistor").with("ohms", 220.0));
    assert_eq!(told(&circuit), []);
}

#[test]
fn a_change_that_takes_no_time_is_no_conflict() {
    // Pin 8 drives high and pin 9 reads. One write to DDRB makes pin 8 read and pin 9 drive low, in the same
    // instant and in both orders of the pins, again and again.
    for (port, turns) in [(0b001, [1, 2, 1, 2]), (0b010, [2, 1, 2, 1])] {
        let mut writes = vec![("PORTB", port)];
        writes.extend(turns.map(|value| ("DDRB", value)));
        assert_eq!(told(&uno(&writes, &["uno:8 uno:9"])), []);
    }
}

#[test]
fn outputs_of_two_boards_are_named_with_their_boards() {
    let high = program(&[("PORTB", 1), ("DDRB", 1)]);
    let low = program(&[("DDRB", 2)]);
    let boards = [("a", high.as_str()), ("b", low.as_str())];
    let circuit = unos(&boards, &["a:8 b:9", "a:GND b:GND"]);
    let other = Some(("b/mcu".to_owned(), 1));
    let code = Diagnostic::OUTPUT_CONFLICT;
    let right = (code, "a/mcu".to_owned(), vec![0], other, 1, [100, 40]);
    assert_eq!(told(&circuit), [right]);
}

#[test]
fn many_pins_that_take_turns_are_all_named_and_not_every_pair() {
    // Pins 8 to 13 on one net, and all kinds of values in DDRB and PORTB.
    let wires: Vec<String> = (8..13).map(|n| format!("uno:{n} uno:{}", n + 1)).collect();
    let wires: Vec<&str> = wires.iter().map(String::as_str).collect();
    let program = "loop: subi r16, 37\n subi r17, 101\n out 0x04, r16\n out 0x05, r17\n rjmp loop";
    let found = told(&unos(&[("uno", program)], &wires));
    let conflicts = found.iter().filter(|f| f.0 == Diagnostic::OUTPUT_CONFLICT);
    let pairs: Vec<&Vec<u16>> = conflicts.map(|f| &f.2).collect();
    assert!((3..=6).contains(&pairs.len()), "{pairs:?}");
    for pin in 0..6 {
        assert!(pairs.iter().any(|pair| pair.contains(&pin)), "{pin}");
    }
}

#[test]
fn each_of_two_joined_pins_has_its_own_current() {
    let circuit = uno(&[("PORTB", 1), ("DDRB", 3)], &["uno:8 uno:9"]);
    let mut simulation = load(&circuit, &Options::default());
    run(&mut simulation, us(1_000));
    let amps = |pin| simulation.pin_amps(&PinRef::new("uno", pin)).unwrap();
    // 100 mA out of pin 8 and into pin 9.
    assert!((amps("8") - 0.1).abs() < 1e-12, "{}", amps("8"));
    assert!((amps("9") + 0.1).abs() < 1e-12, "{}", amps("9"));

    // Both high on one resistor of 100 ohms: 5 V over 112.5 ohms, half of it from each.
    let wires = ["uno:8 uno:9", "uno:9 r1:1", "r1:2 uno:GND"];
    let mut circuit = uno(&[("PORTB", 3), ("DDRB", 3)], &wires);
    circuit
        .parts
        .push(PartSpec::new("r1", "resistor").with("ohms", 100.0));
    let mut simulation = load(&circuit, &Options::default());
    run(&mut simulation, us(1_000));
    for pin in ["8", "9"] {
        let amps = simulation.pin_amps(&PinRef::new("uno", pin)).unwrap();
        assert!((amps - 5.0 / 225.0).abs() < 1e-9, "{pin}: {amps}");
    }
}
