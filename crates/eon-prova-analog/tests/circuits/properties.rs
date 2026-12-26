// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

use super::*;

#[test]
fn what_flows_into_a_net_flows_out() {
    let mut random = Random(1);
    for round in 0..3000 {
        let circuit = random.circuit(12);
        circuit.check(&Limits::default()).unwrap();
        let s = solve(&circuit).unwrap();
        let mut sums = vec![(0.0_f64, 0.0_f64); circuit.nets as usize];
        let mut flow = |node: Node, amps: f64| {
            if let Node::Net(n) = node {
                let sum = &mut sums[n as usize];
                *sum = (sum.0 + amps, sum.1.max(amps.abs()));
            }
        };
        for (element, &amps) in circuit.elements.iter().zip(&s.amps) {
            match *element {
                Element::Resistor { a, b, .. }
                | Element::Switch { a, b, .. }
                | Element::Source { a, b, .. }
                | Element::Junction {
                    anode: a,
                    cathode: b,
                    ..
                } => {
                    flow(a, amps);
                    flow(b, -amps);
                }
                Element::Drive { a, .. } => flow(a, amps),
            }
        }
        // Every net, and the one inside each junction, leaks 10^-12 S to 0 V; a reference net takes back
        // what its whole group leaks.
        let top = s.volts.iter().fold(12.0_f64, |m, v| m.max(v.abs()));
        let leaks = 1e-12 * top * (s.volts.len() + s.amps.len()) as f64;
        for (net, (sum, largest)) in sums.into_iter().enumerate() {
            let off = sum.abs();
            assert!(
                off <= leaks + 2e-12 + 2e-6 * largest,
                "round {round} net {net}: {off} A"
            );
        }
    }
}

#[test]
fn the_order_of_the_elements_means_nothing() {
    let mut random = Random(2);
    for _ in 0..1000 {
        let circuit = random.circuit(10);
        let mut first = solve(&circuit).unwrap();
        let mut order: Vec<usize> = (0..circuit.elements.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, random.below(i as u32 + 1) as usize);
        }
        let shuffled = Circuit {
            nets: circuit.nets,
            elements: order.iter().map(|&e| circuit.elements[e]).collect(),
        };
        let mut second = solve(&shuffled).unwrap();
        // Two elements that are alike in everything may change places.
        let sorted = |elements: &[Element], amps: &[f64]| {
            let named = elements.iter().zip(amps);
            let mut all: Vec<_> = named
                .map(|(e, i)| (format!("{e:?}"), i.to_bits()))
                .collect();
            all.sort_unstable();
            all
        };
        assert_eq!(
            sorted(&circuit.elements, &first.amps),
            sorted(&shuffled.elements, &second.amps)
        );
        (first.amps, second.amps) = (Vec::new(), Vec::new());
        assert_eq!(bits(&first), bits(&second));
        assert_eq!((first.held, first.work), (second.held, second.work));
    }
}

/// The answer of every fifth circuit, as one number. It has to be the same on every machine, and may
/// change only with the equations or the method.
#[test]
fn the_same_bits_everywhere() {
    let mut random = Random(3);
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for _ in 0..500 {
        for word in bits(&solve(&random.circuit(10)).unwrap()) {
            for byte in word.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    assert_eq!(hash, 0xdb97_57bb_018f_6265, "{hash:#x}");
}
