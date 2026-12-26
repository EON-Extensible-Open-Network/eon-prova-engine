// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Circuits nobody builds on purpose. An answer has to be finite; a refusal is an answer as well.

use super::*;
use eon_prova_analog::CircuitError;

/// What a solve may take. The budget inside gives up at 2 000 000 000; these are far below it, which
/// says more than a time on somebody's machine.
fn easy(nets: u32, elements: Vec<Element>, most: u64) -> Solution {
    let s = solved(nets, elements);
    assert!(s.work < most, "{} operations", s.work);
    s
}

#[test]
fn a_chain_of_a_thousand() {
    let mut nodes = vec![Node::Fixed(5.0)];
    nodes.extend((0..999).map(net));
    nodes.push(GROUND);
    let chain = nodes.windows(2).map(|w| resistor(w[0], w[1], 1000.0));
    let s = easy(999, chain.collect(), 20_000_000);
    // A megohm in all: the 10^-12 S to 0 V at each net shows, with n^2 R G / 8 = 1.25e-4.
    near(s.volts[499], 2.5 * (1.0 - 1.25e-4), 1e-6);
    // 333 LEDs, blocked and not
    let chain = nodes[..=333]
        .windows(2)
        .map(|w| diode(w[0], w[1], LED))
        .chain([resistor(net(332), GROUND, 100.0)]);
    easy(333, chain.collect(), 200_000_000);
}

#[test]
fn a_grid_of_nine_hundred() {
    let mut grid = vec![
        resistor(Node::Fixed(5.0), net(0), 1.0),
        resistor(net(899), GROUND, 1.0),
    ];
    for i in 0..900 {
        if i % 30 != 29 {
            grid.push(resistor(net(i), net(i + 1), 100.0));
        }
        if i < 870 {
            grid.push(resistor(net(i), net(i + 30), 100.0));
        }
    }
    let s = easy(900, grid, 200_000_000);
    near(s.volts[0] + s.volts[899], 5.0, 1e-6);
}

#[test]
fn loops_of_a_milliohm() {
    let mut ring: Vec<Element> = (0..200)
        .map(|i| resistor(net(i), net((i + 1) % 200), 0.0))
        .collect();
    ring.push(drive(net(0), 5.0, 0.04));
    ring.push(resistor(net(100), GROUND, 225.0));
    let s = easy(200, ring, 100_000_000);
    near(s.volts[100], 4.5, 1e-3);
}

#[test]
fn a_dense_circuit_is_solved_or_given_up() {
    // every net with every other: no order helps
    let mut all = vec![resistor(Node::Fixed(5.0), net(0), 100.0)];
    for a in 0..140 {
        all.extend((0..a).map(|b| resistor(net(a), net(b), 1e3 + f64::from(a * b))));
    }
    easy(140, all, 100_000_000);
    // too much to eliminate: given up at once, not after a minute
    let mut random = Random(4);
    let pairs = |random: &mut Random| {
        resistor(
            net(random.below(990)),
            net(random.below(990)),
            random.log(1.0, 1e6),
        )
    };
    let elements = (0..9_000).map(|_| pairs(&mut random)).collect();
    let circuit = Circuit {
        nets: 990,
        elements,
    };
    circuit.check(&Limits::default()).unwrap();
    assert!(solve(&circuit).unwrap_err().work < 1_000_000_000);
}

#[test]
fn extreme_values() {
    let mut random = Random(5);
    let ohms = [0.0, 1e-3, 1.0, 1e6, 1e12];
    let volts = [0.0, 1e-6, 5.0, 1e5, -1e5];
    let mut failed = 0;
    for _ in 0..5000 {
        let nets = 1 + random.below(6);
        let mut elements = Vec::new();
        for _ in 0..random.below(16) {
            let mut pick = |from: &[f64; 5]| from[random.below(5) as usize];
            let (r, at, by) = (pick(&ohms), pick(&volts), pick(&volts));
            let siemens = pick(&[0.0, 1e-15, 1e-9, 0.04, 1e9]);
            let model = Junction {
                saturation: pick(&[1e-40, 1e-30, 1e-14, 1e-8, 1e-3]),
                emission: pick(&[0.5, 1.0, 2.0, 5.0, 10.0]),
                ohms: pick(&[1e-6, 1e-3, 1.0, 1e3, 1e12]),
                breakdown: Some(pick(&[0.0, 0.0, 0.5, 30.0, 1e4])).filter(|&v| v > 0.0),
            };
            let a = net(random.below(nets));
            let b = if random.below(3) == 0 {
                Node::Fixed(at)
            } else {
                net(random.below(nets))
            };
            elements.push(match random.below(5) {
                0 => resistor(a, b, r),
                1 => switch(a, b, random.below(2) == 0),
                2 => source(a, b, by, r.max(1e-3)),
                3 => drive(a, by, siemens),
                _ if random.below(2) == 0 => diode(b, a, model),
                _ => diode(a, b, model),
            });
        }
        let circuit = Circuit { nets, elements };
        circuit.check(&Limits::default()).unwrap();
        let Ok(s) = solve(&circuit) else {
            failed += 1;
            continue;
        };
        assert!(s.volts.iter().chain(&s.amps).all(|v| v.is_finite()));
    }
    // Such as 100 kV through a junction and 1 ohm, with 10^12 ohms to hold it all: the rounding of 10^5 A
    // moves the net by volts. It has to be said that there is no answer, and it is.
    assert!(failed <= 6, "{failed} without an answer");
}

#[test]
fn what_makes_no_sense_is_refused() {
    let refused = |element: Element| {
        let elements = vec![resistor(net(0), GROUND, 1.0), element];
        Circuit { nets: 2, elements }
            .check(&Limits::default())
            .unwrap_err()
    };
    for bad in [f64::NAN, f64::INFINITY, -1.0, 2e12] {
        assert_eq!(
            refused(resistor(net(0), net(1), bad)),
            CircuitError::Number(1)
        );
    }
    let with = |change: fn(&mut Junction)| {
        let mut model = LED;
        change(&mut model);
        diode(net(0), net(1), model)
    };
    for bad in [
        with(|m| m.ohms = 0.0),
        with(|m| m.ohms = 0.9e-6),
        with(|m| m.saturation = 0.0),
        with(|m| m.emission = 0.0),
        with(|m| m.saturation = f64::NAN),
        with(|m| m.breakdown = Some(-5.0)),
        source(net(0), net(1), 1e7, 1.0),
        source(net(0), net(1), f64::NAN, 1.0),
        resistor(net(0), Node::Fixed(f64::INFINITY), 1.0),
        drive(net(0), 5.0, -1.0),
    ] {
        assert_eq!(refused(bad), CircuitError::Number(1), "{bad:?}");
    }
    assert_eq!(
        refused(resistor(net(0), net(2), 1.0)),
        CircuitError::UnknownNet(1)
    );
    assert_eq!(
        refused(source(GROUND, Node::Fixed(5.0), 5.0, 0.0)),
        CircuitError::SourceLoop(1)
    );
    let two = vec![
        source(net(0), net(1), 5.0, 0.0),
        source(net(1), net(0), 5.0, 0.0),
    ];
    let circuit = Circuit {
        nets: 2,
        elements: two,
    };
    assert_eq!(
        circuit.check(&Limits::default()),
        Err(CircuitError::SourceLoop(1))
    );
    let many = |nets, elements| Circuit { nets, elements }.check(&Limits::default());
    assert_eq!(
        many(999, vec![diode(net(0), GROUND, LED); 2]),
        Err(CircuitError::TooManyUnknowns { limit: 1000 })
    );
    assert_eq!(
        many(1, vec![resistor(net(0), GROUND, 1.0); 10_001]),
        Err(CircuitError::TooManyElements { limit: 10_000 })
    );
}
