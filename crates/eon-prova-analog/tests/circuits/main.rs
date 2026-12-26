// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Circuits with a formula, circuits solved by other programs, and circuits nobody would build.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "these are tests, also outside the test functions"
)]

mod closed;
mod hostile;
mod properties;
mod tables;

use eon_prova_analog::{solve, Circuit, Element, Junction, Limits, Node, Solution};

const GROUND: Node = Node::Fixed(0.0);
const LED: Junction = Junction {
    saturation: 1e-20,
    emission: 1.8,
    ohms: 2.0,
    breakdown: None,
};

fn net(n: u32) -> Node {
    Node::Net(n)
}

fn resistor(a: Node, b: Node, ohms: f64) -> Element {
    Element::Resistor { a, b, ohms }
}

fn switch(a: Node, b: Node, closed: bool) -> Element {
    let ohms = 0.01;
    Element::Switch { a, b, ohms, closed }
}

fn diode(anode: Node, cathode: Node, model: Junction) -> Element {
    Element::Junction {
        anode,
        cathode,
        model,
    }
}

fn drive(a: Node, volts: f64, siemens: f64) -> Element {
    Element::Drive { a, volts, siemens }
}

fn source(a: Node, b: Node, volts: f64, ohms: f64) -> Element {
    Element::Source { a, b, volts, ohms }
}

fn solved(nets: u32, elements: Vec<Element>) -> Solution {
    let circuit = Circuit { nets, elements };
    circuit.check(&Limits::default()).unwrap();
    solve(&circuit).unwrap()
}

fn near(is: f64, wanted: f64, part: f64) {
    let off = (is - wanted).abs();
    assert!(off <= part * wanted.abs(), "{is} instead of {wanted}");
}

/// Every bit of an answer.
fn bits(s: &Solution) -> Vec<u64> {
    s.volts.iter().chain(&s.amps).map(|v| v.to_bits()).collect()
}

/// The generator `SplitMix64`, by its published algorithm.
struct Random(u64);

impl Random {
    fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.word() % u64::from(n)) as u32
    }

    fn log(&mut self, from: f64, to: f64) -> f64 {
        let at = (self.word() >> 11) as f64 / 9_007_199_254_740_992.0;
        libm::exp(libm::log(from) + at * (libm::log(to) - libm::log(from)))
    }

    /// Anything the crate accepts, between `nets` nets and three fixed ones.
    fn element(&mut self, nets: u32) -> Element {
        let mut node = || match self.below(nets + 3) {
            0 => Node::Fixed(5.0),
            1 => GROUND,
            2 => Node::Fixed(-12.0),
            n => net(n - 3),
        };
        let (a, b) = (node(), node());
        match self.below(8) {
            0..=3 => resistor(a, b, self.log(1e-3, 1e8)),
            4 => switch(a, b, self.below(2) == 0),
            5 => drive(a, f64::from(self.below(6)), self.log(1e-6, 0.1)),
            6 => source(a, b, self.log(0.1, 50.0), self.log(1e-2, 1e3)),
            _ => {
                let model = Junction {
                    saturation: self.log(1e-25, 1e-8),
                    emission: self.log(1.0, 3.0),
                    ohms: self.log(1e-2, 10.0),
                    breakdown: (self.below(3) == 0).then(|| self.log(2.0, 50.0)),
                };
                diode(a, b, model)
            }
        }
    }

    fn circuit(&mut self, most_nets: u32) -> Circuit {
        let nets = 1 + self.below(most_nets);
        let number = nets + self.below(2 * nets + 2);
        let elements = (0..number).map(|_| self.element(nets)).collect();
        Circuit { nets, elements }
    }
}
