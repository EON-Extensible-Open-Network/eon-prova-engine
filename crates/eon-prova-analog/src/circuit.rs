// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

use std::fmt;

/// No element divides by less: a contact, a wire, a pot at its end stop.
pub const LEAST_OHMS: f64 = 1e-3;
pub const MOST_OHMS: f64 = 1e12;
pub const MOST_VOLTS: f64 = 1e6;
/// The least series resistance of a junction.
const LEAST_SERIES: f64 = 1e-6;

/// Where a terminal is connected.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Node {
    /// A net whose voltage is to be found.
    Net(u32),
    /// A net that is held at these volts, whatever current that takes.
    Fixed(f64),
}

/// A diode, an LED or a Zener diode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Junction {
    /// Saturation current in amperes.
    pub saturation: f64,
    /// Emission coefficient: the current grows e-fold in this many thermal voltages.
    pub emission: f64,
    /// Series resistance.
    pub ohms: f64,
    /// It conducts 1 mA backwards at these volts.
    pub breakdown: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Element {
    Resistor {
        a: Node,
        b: Node,
        ohms: f64,
    },
    /// Closed it is a resistor, open it is not there.
    Switch {
        a: Node,
        b: Node,
        ohms: f64,
        closed: bool,
    },
    Junction {
        anode: Node,
        cathode: Node,
        model: Junction,
    },
    /// Holds `a` at `volts` above `b`, behind `ohms`, which may be 0.
    Source {
        a: Node,
        b: Node,
        volts: f64,
        ohms: f64,
    },
    /// What a pin does to a net: volts above the common reference behind a conductance; 0: nothing.
    Drive {
        a: Node,
        volts: f64,
        siemens: f64,
    },
}

/// What [`solve`](crate::solve) works on. `Net(n)` with `n < nets` are its nets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Circuit {
    pub nets: u32,
    pub elements: Vec<Element>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Nets, one more per junction, and one current per small resistance or source.
    pub unknowns: usize,
    pub elements: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            unknowns: 1000,
            elements: 10_000,
        }
    }
}

/// Why a circuit is refused. The number is the place of the element in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CircuitError {
    TooManyUnknowns {
        limit: usize,
    },
    TooManyElements {
        limit: usize,
    },
    UnknownNet(usize),
    /// Not finite, or outside the range that the solver is tested for.
    Number(usize),
    /// This source closes a loop of sources without any resistance.
    SourceLoop(usize),
}

impl fmt::Display for CircuitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CircuitError::TooManyUnknowns { limit } => write!(f, "more than {limit} unknowns"),
            CircuitError::TooManyElements { limit } => write!(f, "more than {limit} elements"),
            CircuitError::UnknownNet(e) => write!(f, "element {e}: no such net"),
            CircuitError::Number(e) => write!(f, "element {e}: a value out of range"),
            CircuitError::SourceLoop(e) => write!(f, "element {e}: closes a loop of ideal sources"),
        }
    }
}

impl std::error::Error for CircuitError {}

impl Element {
    pub(crate) fn ends(&self) -> (Node, Node) {
        match *self {
            Element::Resistor { a, b, .. }
            | Element::Switch { a, b, .. }
            | Element::Source { a, b, .. } => (a, b),
            Element::Junction { anode, cathode, .. } => (anode, cathode),
            Element::Drive { a, volts, .. } => (a, Node::Fixed(volts)),
        }
    }

    /// Nets of its own and branch currents, whatever its switch does.
    fn unknowns(&self) -> usize {
        let branch = |ohms: f64| usize::from(ohms < 1.0);
        match *self {
            Element::Resistor { ohms, .. } | Element::Switch { ohms, .. } => branch(ohms),
            Element::Junction { model, .. } => 1 + branch(model.ohms),
            Element::Source { .. } => 1,
            Element::Drive { siemens, .. } => usize::from(siemens > 1.0),
        }
    }

    /// Every comparison is false for NaN.
    fn in_range(&self) -> bool {
        let volts = |v: f64| v.abs() <= MOST_VOLTS;
        let ohms = |r: f64| (0.0..=MOST_OHMS).contains(&r);
        let node = |n: Node| !matches!(n, Node::Fixed(v) if !volts(v));
        let (a, b) = self.ends();
        node(a)
            && node(b)
            && match *self {
                Element::Resistor { ohms: r, .. } | Element::Switch { ohms: r, .. } => ohms(r),
                Element::Junction { model, .. } => {
                    (1e-40..=1e-3).contains(&model.saturation)
                        && (0.5..=10.0).contains(&model.emission)
                        && (LEAST_SERIES..=MOST_OHMS).contains(&model.ohms)
                        && model.breakdown.is_none_or(|v| (0.5..=1e4).contains(&v))
                }
                Element::Source {
                    volts: v, ohms: r, ..
                } => volts(v) && ohms(r),
                Element::Drive { siemens, .. } => siemens >= 0.0 && siemens.is_finite(),
            }
    }
}

impl Circuit {
    /// To be asked once; after it, `solve` needs only that changed values stay in their ranges.
    pub fn check(&self, limits: &Limits) -> Result<(), CircuitError> {
        if self.elements.len() > limits.elements {
            let limit = limits.elements;
            return Err(CircuitError::TooManyElements { limit });
        }
        let own: usize = self.elements.iter().map(Element::unknowns).sum();
        if own.saturating_add(self.nets as usize) > limits.unknowns {
            let limit = limits.unknowns;
            return Err(CircuitError::TooManyUnknowns { limit });
        }
        let mut sources = Groups::new(self.nets);
        for (number, element) in self.elements.iter().enumerate() {
            let (a, b) = element.ends();
            if [a, b]
                .iter()
                .any(|n| matches!(n, Node::Net(n) if *n >= self.nets))
            {
                return Err(CircuitError::UnknownNet(number));
            }
            if !element.in_range() {
                return Err(CircuitError::Number(number));
            }
            let ideal = matches!(element, Element::Source { ohms, .. } if *ohms <= 0.0);
            if ideal && !sources.join(a, b) {
                return Err(CircuitError::SourceLoop(number));
            }
        }
        Ok(())
    }
}

/// Which nets hang together. All fixed nets are one.
pub(crate) struct Groups(Vec<u32>);

impl Groups {
    pub fn new(nets: u32) -> Groups {
        Groups((0..=nets).collect())
    }

    pub fn root(&mut self, node: Node) -> u32 {
        let fixed = self.0.len() - 1;
        let mut x = match node {
            Node::Net(n) => n as usize,
            Node::Fixed(_) => fixed,
        };
        while self.0[x] as usize != x {
            self.0[x] = self.0[self.0[x] as usize];
            x = self.0[x] as usize;
        }
        x as u32
    }

    /// False: they already did.
    pub fn join(&mut self, a: Node, b: Node) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.min(b) as usize] = a.max(b);
        a != b
    }

    pub fn joined(&mut self, a: Node, b: Node) -> bool {
        self.root(a) == self.root(b)
    }
}
