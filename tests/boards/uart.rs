// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Two Unos that talk (docs/architecture.md, sections 4.4 and 7).

use crate::programs::{blink, ping_pong, EIGHT_N_ONE};
use crate::{edges_until, load, monitor, run, unos, us, wire};
use eon_prova_engine::{Circuit, Options, PartSpec, SimTime, TraceMode};

/// Board `a` begins. Beside them is a board that knows nothing of them.
fn two(through_gates: bool, format: u8) -> Circuit {
    let mut circuit = unos(
        &[
            ("a", &ping_pong(true, format)),
            ("b", &ping_pong(false, format)),
            ("lonely", &blink(200)),
        ],
        &["a:GND.1 b:GND.3"],
    );
    let wires: &[&str] = if through_gates {
        for gate in ["ab", "ba"] {
            circuit.parts.push(PartSpec::new(gate, "buffer"));
        }
        &[
            "a:1 ab:IN",
            "ab:OUT b:0",
            "b:1 ba:IN",
            "ba:OUT a:0",
            "ab:VCC a:5V",
            "ba:VCC b:5V",
            "ab:GND a:GND.2",
            "ba:GND b:GND.2",
        ]
    } else {
        &["a:1 b:0", "b:1 a:0"]
    };
    circuit.connections.extend(wires.iter().map(|w| wire(w)));
    circuit
}

fn options(one_group: bool) -> Options {
    Options {
        trace: TraceMode::Hash,
        one_group,
        ..Options::default()
    }
}

const END: SimTime = us(20_000);

/// Both monitors show what the boards say to each other, if every byte came as it was sent.
fn is_right(a: &[u8], b: &[u8]) -> bool {
    let all = |bytes: &[u8], first: u8| {
        let mut next = first;
        bytes.iter().all(|&byte| {
            let right = byte == next;
            next = next.wrapping_add(2);
            right
        })
    };
    // 20 ms at 90 us for a byte
    all(a, 1) && all(b, 2) && a.len() + b.len() > 200
}

#[test]
fn two_unos_talk_through_a_wire_and_through_gates() {
    for through_gates in [false, true] {
        let mut hashes = Vec::new();
        for one_group in [false, true] {
            let circuit = two(through_gates, EIGHT_N_ONE);
            let mut simulation = load(&circuit, &options(one_group));
            assert_eq!(simulation.groups(), if one_group { 1 } else { 2 });
            run(&mut simulation, END);
            let [a, b] = ["a", "b"].map(|id| monitor(&simulation, id));
            assert!(is_right(&a, &b), "{a:?} {b:?}");
            assert_eq!(simulation.diagnostics(), []);
            hashes.push(simulation.trace_hash());
        }
        assert_eq!(hashes[0], hashes[1], "gates: {through_gates}");
    }
}

#[test]
fn they_agree_on_other_formats_too() {
    // 7E1; 8O2; 6N1, in which the bytes go only to 63
    for (format, first_wrong) in [(0x24, 128), (0x3e, 256), (0x02, 64)] {
        let mut simulation = load(&two(false, format), &options(false));
        let end = us(120 * first_wrong);
        assert_eq!(edges_until(&mut simulation, "a:13", end), [], "{format:#x}");
        let mut other = load(&two(false, format), &options(false));
        assert_eq!(edges_until(&mut other, "b:13", end), [], "{format:#x}");
    }
}

#[test]
fn a_parity_that_differs_is_noticed() {
    let mut circuit = two(false, 0x24);
    let odd = unos(&[("b", &ping_pong(false, 0x34))], &[]).programs.pop();
    circuit.programs.retain(|(id, _)| id != "b");
    circuit.programs.extend(odd);
    let mut simulation = load(&circuit, &options(false));
    let edges = edges_until(&mut simulation, "b:13", us(1_000));
    assert_eq!(edges.len(), 1);
}

/// A receiver looks at the last data bit after 8.5 bits and at the stop bit after 9.5 of its own.
#[test]
fn clocks_may_differ_by_2_percent_and_not_by_6() {
    let talk = |ppm: f64| {
        let mut circuit = two(false, EIGHT_N_ONE);
        let b = circuit.parts.iter_mut().find(|p| p.id == "b").unwrap();
        *b = b.clone().with("clock_ppm", ppm);
        let mut simulation = load(&circuit, &options(false));
        let led = edges_until(&mut simulation, "b:13", END);
        let [a, b] = ["a", "b"].map(|id| monitor(&simulation, id));
        (is_right(&a, &b), a.len() + b.len(), led.len())
    };
    for ppm in [0.0, 20e3, -20e3] {
        let (right, _, led) = talk(ppm);
        assert!(right && led == 0, "{ppm} ppm");
    }
    // b is fast: it looks at the last data bit of 1, a zero, where the stop bit should be.
    assert_eq!(talk(60e3), (false, 1, 1));
    // b is slow: it takes the stop bit for the last data bit, and misses the stop bit itself only if
    // something follows, so it answers. What it says is wrong.
    let (right, bytes, _) = talk(-60e3);
    assert!(!right && bytes > 1);
}
