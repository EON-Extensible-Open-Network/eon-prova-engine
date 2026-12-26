// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Newton from a fixed start, then a ladder of conductances to 0 V, then the sources raised from 0
//! (docs/architecture.md, section 3.3). Nothing outlives one call of [`solve`].

use crate::circuit::{Circuit, Element, Groups, Junction, Node, LEAST_OHMS};
use crate::lu::{NoOrder, Order};
use libm::{exp, log};

/// k·T/q at 27 °C.
pub const THERMAL_VOLTS: f64 = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;
/// From every net to 0 V, and across every junction.
const LEAK: f64 = 1e-12;
const REFERENCE: f64 = 1.0;
const LADDER: [f64; 10] = [1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9, 1e-10, 1e-11, LEAK];
const MOST_ITERATIONS: u32 = 50;
const MOST_RAMP_STEPS: u32 = 400;
const LEAST_RAMP_STEP: f64 = 1e-6;
/// A path of less than this does not hold a net firmly.
const FIRM: f64 = 1e-10;
/// Four units of rounding.
const ROUNDING: f64 = 4.0 * f64::EPSILON / 2.0;
/// Amperes of a Zener diode at its breakdown voltage.
const BREAKDOWN: f64 = 1e-3;
/// After so many operations a solve gives up: seconds.
const MOST_WORK: u64 = 2_000_000_000;

/// What gives a net its voltage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Firmly,
    /// By a blocked junction or by more than 10^10 ohms: the last millivolts may be rounding.
    Barely,
    /// By nothing: no path leads to a fixed voltage. Only differences to its neighbours mean something.
    Not,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solution {
    /// Of the nets of the circuit.
    pub volts: Vec<f64>,
    pub held: Vec<Held>,
    /// Through each element, in the order of the circuit: from `a` to `b`, from anode to cathode. A
    /// source or drive that delivers current from `a` has a negative one.
    pub amps: Vec<f64>,
    /// Operations it took, the same on every machine.
    pub work: u64,
}

/// No solution was found. The last attempt is not shown: it means nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsolved {
    pub work: u64,
}

/// The solution of a circuit that [`Circuit::check`] accepts. Any other gives some answer or none, but
/// never a panic for a value; the nets have to exist.
pub fn solve(circuit: &Circuit) -> Result<Solution, Unsolved> {
    let mut system = System::new(circuit);
    if system.find() {
        if let Some(solution) = system.solution(circuit) {
            return Ok(solution);
        }
    }
    Err(Unsolved { work: system.work })
}

/// A terminal: an unknown or fixed volts.
#[derive(Clone, Copy)]
enum At {
    Unknown(u32),
    Fixed(f64),
}

/// One term of the equations. An element is one of them or, for a junction, two.
#[derive(Clone, Copy)]
enum Law {
    /// A resistance of 1 ohm or more.
    Conductance { a: At, b: At, siemens: f64 },
    /// `a - b - volts - ohms * i = 0`, with `i` an unknown.
    Branch {
        a: At,
        b: At,
        volts: f64,
        ohms: f64,
        i: u32,
    },
    Junction {
        a: At,
        k: At,
        model: Junction,
        number: u32,
    },
}

struct System {
    /// Where the current of each element is read, in the order of the circuit; `None`: it is open.
    meters: Vec<Option<u32>>,
    laws: Vec<Law>,
    /// The nets of the circuit, then one inside each junction, then the branch currents.
    nets: usize,
    size: usize,
    /// Voltage above which the limiter works, and the limited voltage of the last iteration.
    critical: Vec<f64>,
    last: Vec<f64>,
    /// Conductance to 0 V of a net besides the leak.
    reference: Vec<f64>,
    held: Vec<Held>,

    places: Vec<(u32, u32)>,
    /// The place of each entry, in the order in which the laws write them.
    map: Vec<u32>,
    matrix: Vec<f64>,
    residual: Vec<f64>,
    /// The largest term of each row.
    largest: Vec<f64>,
    limited: bool,
    /// The largest fixed voltage.
    top: f64,
    order: Option<Order>,

    x: Vec<f64>,
    leak: f64,
    scale: f64,
    work: u64,
    /// Any further attempt would only take time.
    hopeless: bool,
}

/// Elements in an order that does not depend on the one of the list. Two with one key are the same.
fn key(element: &Element) -> [u64; 9] {
    let node = |n: Node| match n {
        Node::Net(n) => (0, u64::from(n)),
        Node::Fixed(v) => (1, v.to_bits()),
    };
    let (kind, values) = match *element {
        Element::Resistor { ohms, .. } => (0, [ohms, 0.0, 0.0, 0.0]),
        Element::Switch { ohms, closed, .. } => (1, [ohms, f64::from(u8::from(closed)), 0.0, 0.0]),
        Element::Junction { model, .. } => {
            let breakdown = model.breakdown.unwrap_or(0.0);
            let Junction {
                saturation,
                emission,
                ohms,
                ..
            } = model;
            (2, [saturation, emission, ohms, breakdown])
        }
        Element::Source { volts, ohms, .. } => (3, [volts, ohms, 0.0, 0.0]),
        Element::Drive { volts, siemens, .. } => (4, [volts, siemens, 0.0, 0.0]),
    };
    let (a, b) = element.ends();
    let (from, to) = (node(a), node(b));
    let v = values.map(f64::to_bits);
    [kind, from.0, from.1, to.0, to.1, v[0], v[1], v[2], v[3]]
}

/// Both ends on one net: it does nothing to the net, and its current is no unknown.
fn shorted(element: &Element) -> bool {
    matches!(element.ends(), (Node::Net(a), Node::Net(b)) if a == b)
}

/// Of a source: none, or no less than any other element.
fn inner_ohms(ohms: f64) -> f64 {
    if ohms > 0.0 {
        ohms.max(LEAST_OHMS)
    } else {
        0.0
    }
}

/// A resistance with volts in series; with a current of its own in `size` if asked for or needed.
fn resistor(a: At, b: At, volts: f64, ohms: f64, branch: bool, size: &mut u32) -> Law {
    if branch || ohms < 1.0 {
        let i = *size;
        *size += 1;
        Law::Branch {
            a,
            b,
            volts,
            ohms,
            i,
        }
    } else {
        let siemens = 1.0 / ohms;
        Law::Conductance { a, b, siemens }
    }
}

impl System {
    fn new(circuit: &Circuit) -> System {
        let elements = &circuit.elements;
        let mut canonical: Vec<usize> = (0..elements.len()).collect();
        canonical.sort_by_cached_key(|&e| key(&elements[e]));
        let junctions = |e: &&Element| matches!(e, Element::Junction { .. }) && !shorted(e);
        let nets = circuit.nets as usize + elements.iter().filter(junctions).count();

        let mut meters = vec![None; elements.len()];
        let mut laws = Vec::with_capacity(elements.len() * 2);
        let mut critical = Vec::new();
        let mut size = nets as u32;
        let mut inner = circuit.nets;
        let mut top = 0.0_f64;
        let mut at = |node: Node| match node {
            Node::Net(n) => At::Unknown(n),
            Node::Fixed(v) => {
                top = top.max(v.abs());
                At::Fixed(v)
            }
        };
        let mut resistor =
            |a, b, volts, ohms, branch| resistor(a, b, volts, ohms, branch, &mut size);
        for &e in &canonical {
            if shorted(&elements[e]) {
                continue;
            }
            let (a, b) = elements[e].ends();
            let (a, b) = (at(a), at(b));
            let law = match elements[e] {
                Element::Resistor { ohms, .. }
                | Element::Switch {
                    ohms, closed: true, ..
                } => resistor(a, b, 0.0, ohms.max(LEAST_OHMS), false),
                Element::Switch { closed: false, .. } => continue,
                Element::Source { volts, ohms, .. } => {
                    resistor(a, b, volts, inner_ohms(ohms), true)
                }
                Element::Drive { siemens, .. } if siemens <= 0.0 => continue,
                Element::Drive { siemens, .. } if siemens <= 1.0 => {
                    Law::Conductance { a, b, siemens }
                }
                Element::Drive { siemens, .. } => {
                    resistor(a, b, 0.0, (1.0 / siemens).max(LEAST_OHMS), true)
                }
                Element::Junction { model, .. } => {
                    let inside = At::Unknown(inner);
                    let volts = model.emission * THERMAL_VOLTS;
                    inner += 1;
                    laws.push(Law::Junction {
                        a: inside,
                        k: b,
                        model,
                        number: critical.len() as u32,
                    });
                    critical
                        .push(volts * log(volts / (std::f64::consts::SQRT_2 * model.saturation)));
                    resistor(a, inside, 0.0, model.ohms, false)
                }
            };
            meters[e] = Some(laws.len() as u32);
            laws.push(law);
        }
        let size = size as usize;
        let mut system = System {
            meters,
            laws,
            nets,
            size,
            last: vec![0.0; critical.len()],
            critical,
            reference: vec![0.0; nets],
            held: vec![Held::Firmly; nets],
            places: Vec::new(),
            map: Vec::new(),
            matrix: Vec::new(),
            residual: vec![0.0; size],
            largest: vec![0.0; size],
            limited: false,
            top,
            order: None,
            x: vec![0.0; size],
            leak: LEAK,
            scale: 1.0,
            work: 0,
            hopeless: false,
        };
        system.find_references();
        system.find_places();
        system
    }

    /// A group of nets that no path joins to a fixed voltage gets a reference at its first net.
    fn find_references(&mut self) {
        let mut groups = self.groups(|_| true);
        let mut reference = vec![false; self.nets + 1];
        for net in 0..self.nets {
            if !groups.joined(Node::Net(net as u32), Node::Fixed(0.0)) {
                self.held[net] = Held::Not;
                let root = groups.root(Node::Net(net as u32)) as usize;
                if !std::mem::replace(&mut reference[root], true) {
                    self.reference[net] = REFERENCE;
                }
            }
        }
    }

    /// The nets that hang together over the laws that `conducts` accepts.
    fn groups(&self, conducts: impl Fn(&Law) -> bool) -> Groups {
        let node = |at: At| match at {
            At::Unknown(n) => Node::Net(n),
            At::Fixed(v) => Node::Fixed(v),
        };
        let mut groups = Groups::new(self.nets as u32);
        for law in self.laws.iter().filter(|l| conducts(l)) {
            let (Law::Conductance { a, b, .. }
            | Law::Branch { a, b, .. }
            | Law::Junction { a, k: b, .. }) = *law;
            groups.join(node(a), node(b));
        }
        groups
    }

    /// Assembles once to learn which places of the matrix are used.
    fn find_places(&mut self) {
        let mut entries = Vec::with_capacity(self.nets + self.laws.len() * 5);
        self.visit(&mut |row, column, _| entries.push((row, column)));
        self.places.clone_from(&entries);
        self.places.sort_unstable();
        self.places.dedup();
        let place = |e| self.places.binary_search(e).unwrap_or(0) as u32;
        self.map = entries.iter().map(place).collect();
        self.matrix = vec![0.0; self.places.len()];
    }

    fn assemble(&mut self) {
        let mut matrix = std::mem::take(&mut self.matrix);
        let map = std::mem::take(&mut self.map);
        matrix.fill(0.0);
        let mut entry = 0;
        self.visit(&mut |_, _, value| {
            matrix[map[entry] as usize] += value;
            entry += 1;
        });
        self.work += entry as u64;
        self.matrix = matrix;
        self.map = map;
    }

    /// The residual at `x`, and every entry of the Jacobian: row, column, value. Which entries come, and
    /// in which order, does not depend on `x`.
    fn visit(&mut self, entry: &mut impl FnMut(u32, u32, f64)) {
        let System {
            x,
            residual,
            largest,
            last,
            critical,
            scale,
            ..
        } = self;
        residual.fill(0.0);
        largest.fill(0.0);
        self.limited = false;
        for (net, reference) in self.reference.iter().enumerate() {
            let siemens = self.leak + reference;
            residual[net] += siemens * x[net];
            entry(net as u32, net as u32, siemens);
        }
        let volts = |x: &[f64], at: At| match at {
            At::Unknown(n) => x[n as usize],
            At::Fixed(v) => v * *scale,
        };
        let mut term = |row: At, value: f64| {
            if let At::Unknown(row) = row {
                residual[row as usize] += value;
                largest[row as usize] = largest[row as usize].max(value.abs());
            }
        };
        let mut entry = |row: At, column: At, value: f64| {
            if let (At::Unknown(row), At::Unknown(column)) = (row, column) {
                entry(row, column, value);
            }
        };
        for law in &self.laws {
            let (a, b, amps, siemens) = match *law {
                Law::Branch {
                    a,
                    b,
                    volts: source,
                    ohms,
                    i,
                } => {
                    let (i, amps) = (At::Unknown(i), x[i as usize]);
                    term(a, amps);
                    term(b, -amps);
                    term(i, volts(x, a));
                    term(i, -volts(x, b));
                    term(i, -source * *scale);
                    term(i, -ohms * amps);
                    entry(a, i, 1.0);
                    entry(b, i, -1.0);
                    entry(i, a, 1.0);
                    entry(i, b, -1.0);
                    entry(i, i, -ohms);
                    continue;
                }
                Law::Conductance { a, b, siemens } => {
                    (a, b, siemens * (volts(x, a) - volts(x, b)), siemens)
                }
                Law::Junction {
                    a,
                    k,
                    model,
                    number,
                } => {
                    let number = number as usize;
                    let asked = volts(x, a) - volts(x, k);
                    let (at, limited) = limit(asked, last[number], critical[number], &model);
                    last[number] = at;
                    self.limited |= limited;
                    let (amps, siemens) = junction(at, &model);
                    (a, k, amps + siemens * (asked - at), siemens)
                }
            };
            term(a, amps);
            term(b, -amps);
            entry(a, a, siemens);
            entry(b, b, siemens);
            entry(a, b, -siemens);
            entry(b, a, -siemens);
        }
    }

    /// Every row is as near to 0 as asked for; `bare`: as near as rounding allows, and no less.
    fn balanced(&self, bare: bool) -> bool {
        let mut rows = vec![(0.0_f64, 0.0_f64); self.size];
        for (&(row, column), value) in self.places.iter().zip(&self.matrix) {
            let row = &mut rows[row as usize];
            row.0 += (value * self.x[column as usize]).abs();
            row.1 += value;
        }
        rows.iter().enumerate().all(|(r, &(terms, sum))| {
            let (least, fixed) = if r < self.nets {
                (1e-12, sum.abs() * self.top * self.scale)
            } else {
                (1e-6, 0.0)
            };
            let asked = if bare {
                0.0
            } else {
                least + 1e-6 * self.largest[r]
            };
            self.residual[r].abs() <= asked + ROUNDING * (terms + fixed)
        })
    }

    /// From `x`, with the limiter where it stands. False: it does not converge.
    fn newton(&mut self) -> bool {
        let mut small = false;
        for iteration in 0..=MOST_ITERATIONS {
            self.assemble();
            if !self.limited {
                let last = iteration == MOST_ITERATIONS;
                if (small && self.balanced(false)) || (last && self.balanced(true)) {
                    return self.x.iter().all(|v| v.is_finite());
                }
            }
            self.hopeless |= self.work > MOST_WORK;
            if iteration == MOST_ITERATIONS || self.hopeless {
                break;
            }
            let Some(moves) = self.linear() else {
                break;
            };
            small = true;
            for (r, (x, by)) in self.x.iter_mut().zip(moves).enumerate() {
                *x += by;
                let least = if r < self.nets { 1e-6 } else { 1e-9 };
                small &= by.abs() <= least + 1e-6 * x.abs();
            }
        }
        false
    }

    /// One linear system: what to add to `x`.
    fn linear(&mut self) -> Option<Vec<f64>> {
        let (matrix, work) = (&self.matrix, &mut self.work);
        let ready = self.order.as_mut().is_some_and(|o| o.factor(matrix, work));
        if !ready {
            let mut order = match Order::find(self.size, &self.places, matrix, work) {
                Ok(order) => order,
                Err(why) => {
                    self.hopeless |= why == NoOrder::TooDense;
                    return None;
                }
            };
            order.factor(matrix, work);
            self.order = Some(order);
        }
        let mut b: Vec<f64> = self.residual.iter().map(|f| -f).collect();
        self.order.as_mut()?.solve(&mut b);
        b.iter().all(|v| v.is_finite()).then_some(b)
    }

    fn restart(&mut self) {
        self.x.fill(0.0);
        self.last.fill(0.0);
        (self.leak, self.scale) = (LEAK, 1.0);
    }

    fn find(&mut self) -> bool {
        if self.newton() {
            return true;
        }
        self.restart();
        let climbed = LADDER.iter().all(|&leak| {
            self.leak = leak;
            self.newton()
        });
        climbed || self.ramp()
    }

    fn ramp(&mut self) -> bool {
        self.restart();
        let (mut at, mut step) = (0.0, 0.1);
        for _ in 0..MOST_RAMP_STEPS {
            self.scale = f64::min(at + step, 1.0);
            let before = (self.x.clone(), self.last.clone());
            if self.newton() {
                at = self.scale;
                step *= 1.5;
                if at >= 1.0 {
                    return true;
                }
            } else {
                (self.x, self.last) = before;
                step *= 0.25;
                if step < LEAST_RAMP_STEP || self.hopeless {
                    break;
                }
            }
        }
        false
    }

    fn solution(&mut self, circuit: &Circuit) -> Option<Solution> {
        let mut firm = self.groups(|law| match law {
            Law::Conductance { siemens, .. } => *siemens >= FIRM,
            Law::Branch { ohms, .. } => *ohms <= 1.0 / FIRM,
            Law::Junction { number, model, .. } => {
                junction(self.last[*number as usize], model).1 >= FIRM
            }
        });
        let nets = circuit.nets as usize;
        for (net, held) in self.held[..nets].iter_mut().enumerate() {
            if *held == Held::Firmly && !firm.joined(Node::Net(net as u32), Node::Fixed(0.0)) {
                *held = Held::Barely;
            }
        }
        let volts = |at: At| match at {
            At::Unknown(n) => self.x[n as usize],
            At::Fixed(v) => v,
        };
        let through =
            |(law, element): (&Option<u32>, &Element)| match law.map(|l| self.laws[l as usize]) {
                Some(Law::Conductance { a, b, siemens }) => siemens * (volts(a) - volts(b)),
                Some(Law::Branch { i, .. }) => self.x[i as usize],
                Some(Law::Junction { .. }) => 0.0,
                None => match *element {
                    Element::Source { volts, ohms, .. } if ohms > 0.0 => -volts / inner_ohms(ohms),
                    _ => 0.0,
                },
            };
        let meters = self.meters.iter().zip(&circuit.elements);
        let amps: Vec<f64> = meters.map(through).collect();
        amps.iter().all(|i| i.is_finite()).then(|| Solution {
            volts: self.x[..nets].to_vec(),
            held: self.held[..nets].to_vec(),
            amps,
            work: self.work,
        })
    }
}

/// Current and slope of a junction at `v` volts.
fn junction(v: f64, model: &Junction) -> (f64, f64) {
    let (volts, saturation) = (model.emission * THERMAL_VOLTS, model.saturation);
    let (mut amps, mut siemens) = if v >= -3.0 * volts {
        let e = exp(v / volts);
        (saturation * (e - 1.0), saturation * e / volts)
    } else {
        // SPICE's: a smooth way to the saturation current
        let a = 3.0 * volts / (v * std::f64::consts::E);
        let a = a * a * a;
        (-saturation * (1.0 + a), saturation * 3.0 * a / v)
    };
    amps += LEAK * v;
    siemens += LEAK;
    if let Some(breakdown) = model.breakdown {
        let back = BREAKDOWN * exp(((-breakdown - v) / volts).min(80.0));
        amps -= back;
        siemens += back / volts;
    }
    (amps, siemens)
}

/// The voltage to go on with, and whether that is not the one that was asked for.
fn limit(asked: f64, last: f64, critical: f64, model: &Junction) -> (f64, bool) {
    let volts = model.emission * THERMAL_VOLTS;
    match model.breakdown {
        Some(breakdown) if asked < (10.0 * volts - breakdown).min(0.0) => {
            let back = -(asked + breakdown);
            match limit_forward(back, -(last + breakdown), critical, volts) {
                Some(limited) => (-(limited + breakdown), true),
                None => (asked, false),
            }
        }
        _ => match limit_forward(asked, last, critical, volts) {
            Some(limited) => (limited, true),
            None => (asked, false),
        },
    }
}

/// SPICE's `pnjlim`: a step up the exponential is taken in its logarithm.
fn limit_forward(asked: f64, last: f64, critical: f64, volts: f64) -> Option<f64> {
    if asked <= critical || (asked - last).abs() <= 2.0 * volts {
        return None;
    }
    if last <= 0.0 {
        return Some(volts * log(asked / volts));
    }
    let growth = 1.0 + (asked - last) / volts;
    Some(if growth > 0.0 {
        last + volts * log(growth)
    } else {
        critical
    })
}
