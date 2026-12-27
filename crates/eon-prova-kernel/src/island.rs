// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Nets that resistors, switches, junctions and sources join (docs/architecture.md, sections 2.2 and
//! 2.3). An island is solved when something about it has changed, and the answer is remembered.

use crate::net::MAX_VOLTS;
use crate::Work;
use eon_prova_analog::{
    solve, Circuit, Element, Held, Junction, Node, Solution, Unsolved, MOST_OHMS,
};
use eon_prova_time::SimTime;

/// Something in a part that conducts between two of its pins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElementSpec {
    pub what: Conductor,
    /// Numbers of pins. Current from `a` to `b` is positive. The anode of a junction and the positive
    /// end of a source are `a`.
    pub a: u16,
    pub b: u16,
    /// More amperes than this, as the mean between two view closings, are reported: of a junction as
    /// [`crate::Diagnostic::LED_OVER_CURRENT`], of the others as [`crate::Diagnostic::PART_OVER_CURRENT`].
    pub most_amps: Option<f64>,
    /// More heat than this, as the mean between two view closings, is reported
    /// ([`crate::Diagnostic::PART_OVER_POWER`]).
    pub most_heat: Option<Heat>,
    /// More volts than this from `b` to `a`, against a junction, are reported
    /// ([`crate::Diagnostic::REVERSED_PART`]).
    pub most_reverse: Option<f64>,
}

impl ElementSpec {
    /// One that stands everything.
    pub fn new(what: Conductor, a: u16, b: u16) -> ElementSpec {
        ElementSpec {
            what,
            a,
            b,
            most_amps: None,
            most_heat: None,
            most_reverse: None,
        }
    }
}

/// What a resistor stands: `watts` in `ohms`. An element that is a piece of it, one side of a wiper, stands the
/// same heat per ohm. So the limit is a mean square of its current, wherever the wiper is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heat {
    pub watts: f64,
    /// Of the whole resistor.
    pub ohms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Conductor {
    /// Ohms.
    Resistor(f64),
    /// Open it is not there, closed it has these ohms.
    Switch { ohms: f64, closed: bool },
    /// A diode, an LED or a Zener diode.
    Junction(Junction),
    /// Volts behind ohms, which may be 0.
    Source { volts: f64, ohms: f64 },
}

/// An island remembers the answers to this many states of its inputs, the oldest goes first.
const MOST_STATES: usize = 64;
/// All states of a large island together: inputs, nets and elements.
const MOST_NUMBERS: usize = 1 << 16;

/// The exact bits of what can change: volts and siemens of a drive, or the value of an element.
pub(crate) type Input = [u64; 2];

pub(crate) fn input_of(element: &Element) -> Input {
    match *element {
        Element::Drive { volts, siemens, .. } => [volts.to_bits(), siemens.to_bits()],
        Element::Resistor { ohms, .. } => [ohms.to_bits(), 0],
        Element::Switch { closed, .. } => [closed.into(), 0],
        Element::Source { volts, .. } => [volts.to_bits(), 0],
        Element::Junction { .. } => [0, 0],
    }
}

/// The value that a part gives to an element while it runs, made to fit. `None`: it has none.
pub(crate) fn input_from(element: &Element, value: f64) -> Option<Input> {
    let most = match element {
        Element::Resistor { .. } => {
            return known(value).map(|v| [v.clamp(0.0, MOST_OHMS).to_bits(), 0])
        }
        Element::Switch { .. } => return known(value).map(|v| [(v.abs() > 0.0).into(), 0]),
        Element::Source { .. } => MAX_VOLTS,
        Element::Junction { .. } | Element::Drive { .. } => return None,
    };
    known(value).map(|v| [v.clamp(-most, most).to_bits(), 0])
}

fn known(value: f64) -> Option<f64> {
    (!value.is_nan()).then_some(value)
}

fn change(element: &mut Element, input: Input) {
    let first = f64::from_bits(input[0]);
    match element {
        Element::Drive { volts, siemens, .. } => {
            (*volts, *siemens) = (first, f64::from_bits(input[1]));
        }
        Element::Resistor { ohms, .. } => *ohms = first,
        Element::Switch { closed, .. } => *closed = input[0] != 0,
        Element::Source { volts, .. } => *volts = first,
        Element::Junction { .. } => {}
    }
}

/// The hash of a state is the exclusive or of these, so one changed input costs two of them.
fn mix(place: usize, input: Input) -> u64 {
    let mut x = input[0] ^ (place as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ x >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    x = (x ^ x >> 32 ^ input[1]).wrapping_mul(0xd6e8_feb8_6659_fd93);
    x ^ x >> 32
}

/// What is added up of the current of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sum {
    /// Ampere-picoseconds, back and forth taken from each other.
    Amps,
    /// The same without regard to the direction.
    Size,
    /// Square amperes times picoseconds: the heat in each ohm.
    Square,
}

impl Sum {
    const ALL: [Sum; 3] = [Sum::Amps, Sum::Size, Sum::Square];

    fn of(self, amps: f64) -> f64 {
        match self {
            Sum::Amps => amps,
            Sum::Size => amps.abs(),
            Sum::Square => amps * amps,
        }
    }
}

#[derive(Clone)]
struct State {
    hash: u64,
    inputs: Vec<Input>,
    solution: Solution,
    /// How long the island was in it, without the present stay.
    ps: u64,
}

#[derive(Clone)]
pub(crate) struct Island {
    /// Numbers in the group, in canonical order. Net `n` of the circuit is `nets[n]`.
    pub nets: Vec<u32>,
    /// The pins that can drive one of the nets. They are the first inputs and elements of the circuit.
    pub drives: Vec<u32>,
    pub touched: bool,
    /// Elements of the group that have a `most_reverse`.
    pub watched: Vec<u32>,
    circuit: Circuit,
    inputs: Vec<Input>,
    /// The element of the circuit that an input belongs to.
    targets: Vec<u32>,
    hash: u64,
    states: Vec<State>,
    most: usize,
    /// The place in `states` that is given away next when all are used.
    oldest: usize,
    /// The state it is in since `since`; `None` before the first instant.
    now: Option<usize>,
    since: SimTime,
    /// Each sum of [`Sum`] over the states that are forgotten, for each element of the circuit.
    before: Vec<[f64; 3]>,
}

/// What [`Island::settle`] has found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    /// The state it was in.
    Same,
    Remembered,
    Solved,
}

impl Island {
    /// `changing` are the elements of the circuit, after the drives, whose value may change.
    pub fn new(nets: Vec<u32>, drives: Vec<u32>, circuit: Circuit, changing: &[u32]) -> Island {
        let mut targets: Vec<u32> = (0..drives.len() as u32).collect();
        targets.extend(changing);
        let inputs: Vec<Input> = targets
            .iter()
            .map(|&t| input_of(&circuit.elements[t as usize]))
            .collect();
        let hash = inputs.iter().enumerate().map(|(n, &i)| mix(n, i));
        let numbers = inputs.len() + nets.len() + circuit.elements.len();
        Island {
            hash: hash.fold(0, |a, b| a ^ b),
            most: (MOST_NUMBERS / numbers.max(1)).clamp(2, MOST_STATES),
            before: vec![[0.0; 3]; circuit.elements.len()],
            states: Vec::new(),
            oldest: 0,
            now: None,
            since: SimTime::ZERO,
            touched: false,
            watched: Vec::new(),
            nets,
            drives,
            circuit,
            inputs,
            targets,
        }
    }

    /// False: it is what it was.
    pub fn set(&mut self, place: u32, input: Input) -> bool {
        let place = place as usize;
        let old = std::mem::replace(&mut self.inputs[place], input);
        self.hash ^= mix(place, old) ^ mix(place, input);
        old != input
    }

    pub fn settle(&mut self, t: SimTime, work: &mut Work) -> Result<Settled, Unsolved> {
        self.touched = false;
        work.take(1 + self.nets.len() as u64);
        let known = |s: &State| s.hash == self.hash && s.inputs == self.inputs;
        let place = self.states.iter().position(known);
        if place.is_some() && place == self.now {
            return Ok(Settled::Same);
        }
        let solved = if place.is_none() {
            for (&target, &input) in self.targets.iter().zip(&self.inputs) {
                change(&mut self.circuit.elements[target as usize], input);
            }
            let solution = solve(&self.circuit).inspect_err(|e| work.take(e.work))?;
            work.take(solution.work);
            Some(solution)
        } else {
            None
        };
        if let Some(now) = self.now {
            self.states[now].ps += t.since(self.since).ps();
        }
        self.since = t;
        let Some(solution) = solved else {
            self.now = place;
            return Ok(Settled::Remembered);
        };
        let state = State {
            hash: self.hash,
            inputs: self.inputs.clone(),
            solution,
            ps: 0,
        };
        if self.states.len() < self.most {
            self.states.push(state);
            self.now = Some(self.states.len() - 1);
        } else {
            let old = std::mem::replace(&mut self.states[self.oldest], state);
            for (sums, &amps) in self.before.iter_mut().zip(&old.solution.amps) {
                for (sum, of) in sums.iter_mut().zip(Sum::ALL) {
                    *sum += of.of(amps) * old.ps as f64;
                }
            }
            self.now = Some(self.oldest);
            self.oldest = (self.oldest + 1) % self.most;
        }
        Ok(Settled::Solved)
    }

    fn present(&self) -> Option<&Solution> {
        self.now.map(|n| &self.states[n].solution)
    }

    /// Of net `n` of the circuit. Before the first instant nothing holds it.
    pub fn net(&self, n: usize) -> (f64, Held) {
        self.present()
            .map_or((0.0, Held::Not), |s| (s.volts[n], s.held[n]))
    }

    /// Through an element of the circuit.
    pub fn amps(&self, element: u32) -> f64 {
        self.present().map_or(0.0, |s| s.amps[element as usize])
    }

    /// The volts from the cathode to the anode of a junction of the circuit, if both ends are firmly held.
    pub fn reverse(&self, element: u32) -> Option<f64> {
        let Element::Junction { anode, cathode, .. } = self.circuit.elements[element as usize]
        else {
            return None;
        };
        let volts = |node| match node {
            Node::Fixed(volts) => Some(volts),
            Node::Net(n) => {
                let (volts, held) = self.net(n as usize);
                (held == Held::Firmly).then_some(volts)
            }
        };
        Some(volts(cathode)? - volts(anode)?)
    }

    pub fn since(&self) -> SimTime {
        self.since
    }

    /// What has flowed through an element of the circuit until `at`, in ampere-picoseconds. `at` must not
    /// be before the last change. Each state counts whole picoseconds, so nothing is lost however often
    /// the island changes.
    pub fn flowed(&self, element: u32, at: SimTime) -> f64 {
        self.sum(Sum::Amps, element, at)
    }

    /// The same for another sum.
    pub fn sum(&self, of: Sum, element: u32, at: SimTime) -> f64 {
        let e = element as usize;
        let mut sum = self.before[e][of as usize];
        for (n, state) in self.states.iter().enumerate() {
            let open = if self.now == Some(n) {
                at.since(self.since).ps()
            } else {
                0
            };
            sum += of.of(state.solution.amps[e]) * (state.ps + open) as f64;
        }
        sum
    }

    /// The numbers that [`Island::flowed`] adds.
    pub fn states(&self) -> usize {
        self.states.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Settled::{Remembered, Same, Solved};

    /// A pin with 25 ohms, 220 ohms and an LED to ground.
    fn led() -> Island {
        let (a, b) = (Node::Net(0), Node::Net(1));
        let model = Junction {
            saturation: 1e-20,
            emission: 1.8,
            ohms: 2.0,
            breakdown: None,
        };
        let drive = Element::Drive {
            a,
            volts: 0.0,
            siemens: 0.0,
        };
        let resistor = Element::Resistor { a, b, ohms: 220.0 };
        let led = Element::Junction {
            anode: b,
            cathode: Node::Fixed(0.0),
            model,
        };
        let circuit = Circuit {
            nets: 2,
            elements: vec![drive, resistor, led],
        };
        Island::new(vec![0, 1], vec![0], circuit, &[1])
    }

    fn volts(volts: f64) -> Input {
        [volts.to_bits(), 0.04_f64.to_bits()]
    }

    fn ps(ps: u64) -> SimTime {
        SimTime::from_ps(ps)
    }

    #[test]
    fn a_state_is_solved_once_and_remembered() {
        let mut island = led();
        let mut work = Work::new(u64::MAX);
        let mut found = Vec::new();
        for (t, v) in (1..).zip([0.0, 5.0, 0.0, 5.0, 5.0, 0.0]) {
            island.set(0, volts(v));
            found.push(island.settle(ps(t), &mut work).unwrap());
        }
        assert_eq!(
            found,
            [Solved, Solved, Remembered, Remembered, Same, Remembered]
        );
        // An element that changes and changes back.
        let slide = |ohms: f64| [ohms.to_bits(), 0];
        assert!(island.set(1, slide(1e3)) && !island.set(1, slide(1e3)));
        assert_eq!(island.settle(ps(7), &mut work), Ok(Solved));
        assert!(island.set(1, slide(220.0)));
        assert_eq!(island.settle(ps(8), &mut work), Ok(Remembered));
    }

    #[test]
    fn the_oldest_state_goes_and_nothing_of_it_is_lost() {
        let mut island = led();
        let mut work = Work::new(u64::MAX);
        let of = |n: u64| (n * 37 % 100) as f64 / 20.0;
        let mut first = Vec::new();
        let (mut sum, mut heat, mut now) = (0.0, 0.0, 0.0_f64);
        for n in 0..300 {
            island.set(0, volts(of(n)));
            let settled = island.settle(ps(1_000 * n * n), &mut work);
            // 64 of a hundred states in turn: each is gone before it comes again.
            assert_eq!(settled, Ok(Settled::Solved));
            assert_eq!(island.states(), (n as usize + 1).min(MOST_STATES));
            let stay = (1_000 * (2 * n).saturating_sub(1)) as f64;
            sum += now * stay;
            heat += now * now * stay;
            now = island.amps(2);
            let flowed = island.flowed(2, ps(1_000 * n * n));
            assert!((flowed - sum).abs() <= 1e-12 * sum, "{flowed}, not {sum}");
            let size = island.sum(Sum::Size, 2, ps(1_000 * n * n));
            assert_eq!(flowed.to_bits(), size.to_bits());
            let heated = island.sum(Sum::Square, 2, ps(1_000 * n * n));
            assert!(
                (heated - heat).abs() <= 1e-12 * heat,
                "{heated}, not {heat}"
            );
            let bits = [now.to_bits(), island.net(1).0.to_bits()];
            if n < 100 {
                first.push(bits);
            } else {
                assert_eq!(first[n as usize % 100], bits);
            }
        }
    }

    #[test]
    fn a_large_island_remembers_less() {
        let resistor = Element::Resistor {
            a: Node::Fixed(0.0),
            b: Node::Fixed(5.0),
            ohms: 1.0,
        };
        let elements = |n| Circuit {
            nets: 0,
            elements: vec![resistor; n],
        };
        let most = |n| Island::new(vec![], vec![], elements(n), &[]).most;
        assert_eq!(
            [most(1), most(1_024), most(8_192), most(65_535)],
            [64, 64, 8, 2]
        );
    }
}
