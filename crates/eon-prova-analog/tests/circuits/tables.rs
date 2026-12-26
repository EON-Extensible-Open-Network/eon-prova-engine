// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Answers of other programs, committed with the scripts that make them (`tests/tables`).

use super::*;
use eon_prova_analog::Held;

struct Case {
    name: String,
    circuit: Circuit,
    volts: Vec<f64>,
    amps: Vec<f64>,
}

fn node(text: &str) -> Node {
    match text.strip_prefix('n') {
        Some(number) => net(number.parse().unwrap()),
        None => Node::Fixed(text[1..].parse().unwrap()),
    }
}

fn read(table: &str) -> Vec<Case> {
    let mut cases: Vec<Case> = Vec::new();
    for line in table.lines() {
        let mut words = line.split_whitespace();
        let kind = words.next().unwrap();
        let words: Vec<&str> = words.collect();
        let value = |i: usize| words[i].parse::<f64>().unwrap();
        if kind == "circuit" {
            let (nets, elements) = (words[1].parse().unwrap(), Vec::new());
            cases.push(Case {
                name: words[0].into(),
                circuit: Circuit { nets, elements },
                volts: Vec::new(),
                amps: Vec::new(),
            });
            continue;
        }
        let case = cases.last_mut().unwrap();
        let all = || words.iter().map(|w| w.parse().unwrap()).collect();
        case.circuit.elements.push(match kind {
            "=" => {
                case.volts = all();
                continue;
            }
            "~" => {
                case.amps = all();
                continue;
            }
            "R" => resistor(node(words[0]), node(words[1]), value(2)),
            "S" => Element::Switch {
                a: node(words[0]),
                b: node(words[1]),
                ohms: value(2),
                closed: words[3] == "1",
            },
            "D" => {
                let model = Junction {
                    saturation: value(2),
                    emission: value(3),
                    ohms: value(4),
                    breakdown: Some(value(5)).filter(|&v| v > 0.0),
                };
                diode(node(words[0]), node(words[1]), model)
            }
            "V" => source(node(words[0]), node(words[1]), value(2), value(3)),
            "P" => drive(node(words[0]), value(1), value(2)),
            _ => panic!("{line}"),
        });
    }
    cases
}

#[test]
fn as_with_60_digits() {
    let cases = read(include_str!("../tables/exact.txt"));
    assert_eq!(cases.len(), 84);
    for case in cases {
        let s = solved(case.circuit.nets, case.circuit.elements);
        assert_eq!(s.volts.len(), case.volts.len());
        for (net, (is, wanted)) in s.volts.iter().zip(&case.volts).enumerate() {
            let off = (is - wanted).abs();
            // Asked for: 1 mV + 0.1 %. Found: a hundred times better, but for nets that nothing holds.
            let asked = if s.held[net] == Held::Barely {
                1e-3
            } else {
                1e-5
            };
            let name = &case.name;
            assert!(
                off <= asked * (1.0 + wanted.abs()),
                "{name} net {net}: {is} instead of {wanted}, {:?}",
                s.held[net]
            );
        }
    }
}

fn nets_of(element: &Element) -> Vec<usize> {
    let ends = match *element {
        Element::Resistor { a, b, .. }
        | Element::Switch { a, b, .. }
        | Element::Source { a, b, .. } => [a, b],
        Element::Junction { anode, cathode, .. } => [anode, cathode],
        Element::Drive { a, .. } => [a, GROUND],
    };
    let number = |end| match end {
        Node::Net(n) => Some(n as usize),
        Node::Fixed(_) => None,
    };
    ends.into_iter().filter_map(number).collect()
}

#[test]
fn as_ngspice_says() {
    let cases = read(include_str!("../tables/ngspice.txt"));
    assert_eq!(cases.len(), 15);
    let mut firm = 0;
    for case in cases {
        let mut carried = vec![0.0_f64; case.circuit.nets as usize];
        for (element, amps) in case.circuit.elements.iter().zip(&case.amps) {
            for net in nets_of(element) {
                carried[net] = carried[net].max(amps.abs());
            }
        }
        let s = solved(case.circuit.nets, case.circuit.elements);
        let name = &case.name;
        assert_eq!(
            (s.volts.len(), s.amps.len()),
            (case.volts.len(), case.amps.len())
        );
        for (net, (is, wanted)) in s.volts.iter().zip(&case.volts).enumerate() {
            // Where less than a nanoampere arrives only leaks decide, and those of ngspice are not the same:
            // it has none from a net to 0 V.
            if carried[net] < 1e-9 {
                continue;
            }
            firm += 1;
            let off = (is - wanted).abs();
            assert!(
                off <= 1e-3 + 1e-3 * wanted.abs(),
                "{name} net {net}: {is} instead of {wanted}"
            );
        }
        for (element, (is, wanted)) in s.amps.iter().zip(&case.amps).enumerate() {
            // Under a nanoampere the leaks of the two programs are not the same.
            let off = (is - wanted).abs();
            assert!(
                off <= 1e-9 + 1e-2 * wanted.abs(),
                "{name} element {element}: {is} instead of {wanted}"
            );
        }
    }
    assert!(firm > 50, "{firm} nets compared");
}
