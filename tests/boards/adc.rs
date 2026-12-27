// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The analog converter of an Uno beside what is on its pins. The programs put the result on the pins 8 and 9
//! (its high bits) and 0 to 7.

use crate::golden::{assembled, library, options, us, wire};
use crate::run;
use eon_prova_engine::{Circuit, Diagnostic, PartSpec, PinRef, Simulation};

/// Converts again and again with this ADMUX and ADCSRA; `first` runs once.
pub(crate) fn converting(first: &str, admux: u8, adcsra: u8) -> String {
    format!(
        "ldi r16, 0xff\n out 0x0a, r16\n ldi r16, 3\n out 0x04, r16\n {first}
        ldi r16, {admux}\n sts 0x7c, r16
loop:   ldi r16, {adcsra}\n sts 0x7a, r16
wait:   lds r17, 0x7a\n sbrc r17, 6\n rjmp wait
        lds r18, 0x78\n lds r19, 0x79\n out 0x0b, r18\n out 0x05, r19\n rjmp loop"
    )
    .replace("\\\n", "\n")
}

fn circuit(program: &str, parts: &[(&str, f64)], wires: &[&str]) -> Circuit {
    let mut all = vec![PartSpec::new("uno", "arduino-uno-r3")];
    for (name, ohms) in parts {
        all.push(PartSpec::new(name, "resistor").with("ohms", *ohms));
    }
    Circuit {
        parts: all,
        connections: wires.iter().map(|w| wire(w)).collect(),
        programs: vec![("uno".into(), assembled(program))],
        ..Circuit::default()
    }
}

pub(crate) fn result(simulation: &Simulation) -> u16 {
    let bit = |pin: u16| {
        let pin = PinRef::new("uno", &pin.to_string());
        u16::from(simulation.pin(&pin).unwrap().volts > 2.5)
    };
    (0..10).fold(0, |all, pin| all | bit(pin) << pin)
}

fn read(circuit: &Circuit) -> (u16, Vec<&'static str>) {
    let (mut simulation, _) = Simulation::new(circuit, &library(), &options()).unwrap();
    run(&mut simulation, us(1000));
    let said = simulation.diagnostics().iter().map(|d| d.what.code);
    (result(&simulation), said.collect())
}

#[test]
fn it_reads_a_divider_on_every_analog_pin() {
    for channel in 0..6_u8 {
        for (up, down) in [(1e3, 3e3), (1e3, 1e3), (3e3, 1e3)] {
            let program = converting("", 0x40 | channel, 0xc4);
            let pin = format!("uno:A{channel}");
            let wires = [
                "uno:5V a:1".to_owned(),
                format!("a:2 {pin}"),
                format!("b:1 {pin}"),
                "b:2 uno:GND.1".to_owned(),
            ];
            let wires: Vec<&str> = wires.iter().map(String::as_str).collect();
            let circuit = circuit(&program, &[("a", up), ("b", down)], &wires);
            let expected = (down / (up + down) * 1024.0) as u16;
            let (code, said) = read(&circuit);
            assert!(
                code.abs_diff(expected) <= 1,
                "A{channel}: {code} {expected}"
            );
            assert_eq!(said, Vec::<&str>::new());
        }
    }
}

#[test]
fn it_reads_rails_its_own_pull_up_its_own_output_and_what_is_inside() {
    let (aref, avcc, inner) = (0x00, 0x40, 0xc0);
    for (first, admux, wires, expected) in [
        ("", avcc, &["uno:A0 uno:5V"][..], 1023),
        ("", avcc, &["uno:A0 uno:GND.1"], 0),
        ("", avcc, &["uno:A0 uno:3.3V"], 675),
        ("sbi 0x08, 0", avcc, &[], 1023),
        ("sbi 0x07, 0", avcc, &[], 0),
        ("sbi 0x07, 0\n sbi 0x08, 0", avcc, &[], 1023),
        ("", avcc | 0xe, &[], 225),
        ("", avcc | 0xf, &[], 0),
        ("", inner, &["uno:A0 uno:3.3V"], 1023),
        // 378.125 mV is the step 352 itself; in f64 it falls just below, in avr8js too.
        ("", inner | 8, &[], 351),
        ("", aref | 0xe, &["uno:AREF uno:3.3V"], 341),
        ("", aref, &["uno:A0 uno:3.3V", "uno:AREF uno:5V"], 675),
    ] {
        let first = first.replace("\\\n", "\n");
        let circuit = circuit(&converting(&first, admux, 0xc4), &[], wires);
        assert_eq!(
            read(&circuit),
            (expected, vec![]),
            "{first} {admux:#x} {wires:?}"
        );
    }
}

/// Datasheet, 28.8: the reference input is 32 kilohm to ground, so without a source there it is 0 V.
#[test]
fn an_open_aref_as_the_reference_gives_the_most_and_is_told_once() {
    let circuit = circuit(&converting("", 0x00, 0xc4), &[], &["uno:A0 uno:3.3V"]);
    assert_eq!(read(&circuit), (1023, vec![Diagnostic::FLOATING_INPUT]));
}

#[test]
fn a_pin_that_nothing_drives_reads_noise_of_the_seed() {
    let read = |seed, wires: &[&str], parts: &[(&str, f64)]| {
        let mut circuit = circuit(&converting("", 0x40, 0xc4), parts, wires);
        circuit.seed = seed;
        let (mut simulation, _) = Simulation::new(&circuit, &library(), &options()).unwrap();
        let mut codes = Vec::new();
        for n in 1..=40 {
            run(&mut simulation, us(n * 100));
            codes.push(result(&simulation));
        }
        // A floating net is looked for when views close, every 1/60 s.
        run(&mut simulation, us(20_000));
        (
            codes,
            simulation.trace_hash(),
            simulation.diagnostics().len(),
        )
    };
    let first = read(1, &[], &[]);
    assert_eq!(first, read(1, &[], &[]));
    assert_ne!(first.0, read(2, &[], &[]).0);
    let (least, most) = (first.0.iter().min().unwrap(), first.0.iter().max().unwrap());
    assert!(*least < 300 && *most > 700, "{:?}", first.0);
    assert_eq!(first.2, 0);
    // With a part on the net it is a missing wire, and that is said as before.
    assert_eq!(read(1, &["a:1 uno:A0"], &[("a", 1e3)]).2, 1);
}

/// Pin 13 goes high `delay` cycles after the start of the conversion and drives A0 through a wire. Datasheet,
/// 23.4: the chip holds the input 13.5 steps of the ADC clock after the start of the first conversion.
/// avr8js reads it at the start and would give 0 in both.
#[test]
fn a_conversion_reads_the_pin_at_the_instant_of_the_datasheet() {
    // 13.5 * 16 = 216 cycles. SBI is the only thing the loop of 3 cycles is followed by.
    for (loops, expected) in [(69, 1023), (75, 0)] {
        let program = format!(
            "ldi r16, 0xff\n out 0x0a, r16\n ldi r16, 0x23\n out 0x04, r16\n ldi r16, 0x40\n sts 0x7c, r16
            ldi r17, {loops}\n ldi r16, 0xc4\n sts 0x7a, r16
delay:      dec r17\n brne delay\n sbi 0x05, 5
wait:       lds r17, 0x7a\n sbrc r17, 6\n rjmp wait
            lds r18, 0x78\n lds r19, 0x79\n out 0x0b, r18\n ori r19, 0x20\n out 0x05, r19\nend: rjmp end"
        )
        .replace("\\\n", "\n");
        let circuit = circuit(&program, &[], &["uno:13 uno:A0"]);
        assert_eq!(read(&circuit), (expected, vec![]), "{loops}");
    }
}

/// As every course on the registers does it: start, wait for ADIF, clear it with a one, read. The high bits
/// of A0 come on the pins 0 to 7 and those of A1 on 8 to 13.
#[test]
fn a_program_that_polls_adif_reads_two_voltages_one_after_the_other() {
    let read = |channel: u8, port: &str| {
        format!(
            "ldi r16, {}\n sts 0x7c, r16
            lds r16, 0x7a\n ori r16, 0x40\n sts 0x7a, r16
wait{channel}: lds r17, 0x7a\n sbrs r17, 4\n rjmp wait{channel}
            lds r16, 0x7a\n ori r16, 0x10\n sts 0x7a, r16
            lds r18, 0x79\n {port}\n",
            0x60 | channel // AVCC, the result at the left
        )
    };
    let program = format!(
        "ldi r16, 0xff\n out 0x0a, r16\n out 0x04, r16\n ldi r16, 0x84\n sts 0x7a, r16
loop: {}{}rjmp loop",
        read(0, "out 0x0b, r18"),
        read(1, "lsr r18\n lsr r18\n out 0x05, r18")
    );
    let wires = [
        "uno:A0 uno:3.3V",
        "uno:A1 a:2",
        "a:1 uno:5V",
        "b:1 a:2",
        "b:2 uno:GND.1",
    ];
    let circuit = circuit(&program, &[("a", 3e3), ("b", 1e3)], &wires);
    let (mut simulation, _) = Simulation::new(&circuit, &library(), &options()).unwrap();
    run(&mut simulation, us(1000));
    let bits = |pins: std::ops::Range<u32>| {
        let high = |pin: &u32| {
            let pin = PinRef::new("uno", &pin.to_string());
            simulation.pin(&pin).unwrap().volts > 2.5
        };
        let first = pins.start;
        pins.filter(high)
            .fold(0, |all, pin| all | 1 << (pin - first))
    };
    // 3.3 V of 5 V are 675 of 1024, 1.25 V are 255 or 256.
    assert_eq!(bits(0..8), 675 >> 2);
    assert!(
        [255 >> 4, 256 >> 4].contains(&bits(8..14)),
        "{}",
        bits(8..14)
    );
}
