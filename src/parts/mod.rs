// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The parts that are not boards, one module each with its model card (docs/architecture.md, sections 5.1
//! and 5.3). Each is metal and elements of the kernel; those that a person moves
//! have a behaviour, which moves the switch or the wiper. `uno` is only a card: the board is built in `src/uno.rs`.

pub(crate) mod breadboard;
pub(crate) mod button;
pub(crate) mod buzzer;
pub(crate) mod led;
pub(crate) mod potentiometer;
pub(crate) mod resistor;
pub(crate) mod rgb_led;
pub(crate) mod servo;
pub(crate) mod slide_switch;
pub(crate) mod uno;

pub(crate) use uno::{CHIP_AMPS, LOW_AMPS, PIN_AMPS, USB_AMPS};

use crate::Build;

/// What a part type is, told once: the library, the cards, the limits and the attributes that its builder
/// reads all come from here. A window and a project check reads it through [`describe`].
#[derive(Debug)]
pub struct Part {
    /// Its name in the project.
    pub kind: &'static str,
    /// Adds it to a circuit.
    pub build: Build,
    /// `None` for a bare chip.
    pub card: Option<&'static ModelCard>,
    pub pins: Pins,
    /// The attributes that it reads, without the limits, which are those of its card.
    pub properties: &'static [Property],
    /// By their numbers in [`crate::Simulation::frame`].
    pub views: &'static [View],
}

/// The pins in the order of their numbers.
#[derive(Debug)]
pub enum Pins {
    Named(&'static [&'static str]),
    /// Too many to write down.
    Rule(fn() -> Vec<String>),
}

impl Pins {
    pub fn names(&self) -> Vec<String> {
        match self {
            Pins::Named(names) => names.iter().map(|&n| n.into()).collect(),
            Pins::Rule(rule) => rule(),
        }
    }
}

/// An attribute of a part.
#[derive(Debug)]
pub struct Property {
    pub name: &'static str,
    pub what: What,
    /// It also is a control of this name, which moves during a run. The value of a number is that of the
    /// control; of a word it is its place among the words.
    pub live: bool,
    /// The simulation is the same whatever it says.
    pub idle: bool,
}

/// What can be written into an attribute.
#[derive(Debug)]
pub enum What {
    /// A number between two others, both included.
    Number {
        default: f64,
        least: f64,
        most: f64,
        unit: &'static str,
    },
    /// The same, or this word, which is the default.
    NumberOr {
        word: &'static str,
        least: f64,
        most: f64,
        unit: &'static str,
    },
    /// One of these words. The first is the default.
    Choice(&'static [&'static str]),
    /// Any text, with its default.
    Text(&'static str),
}

/// Something that a part shows while it runs.
#[derive(Debug)]
pub struct View {
    pub name: &'static str,
    /// The unit of a number; `None`: a level.
    pub unit: Option<&'static str>,
}

impl Property {
    pub(crate) const fn new(name: &'static str, what: What) -> Property {
        Property {
            name,
            what,
            live: false,
            idle: false,
        }
    }

    pub(crate) const fn live(mut self) -> Property {
        self.live = true;
        self
    }

    pub(crate) const fn idle(mut self) -> Property {
        self.idle = true;
        self
    }
}

impl Part {
    /// The attribute of this name; `None` if it has none, or if it is one of its limits.
    pub fn property(&self, name: &str) -> Option<&'static Property> {
        self.properties.iter().find(|p| p.name == name)
    }

    /// What it stands unless the project says something else.
    pub fn limits(&self) -> &'static [Limit] {
        match self.card {
            Some(card) => card.limits,
            None if self.kind == "atmega328p" => uno::CHIP_LIMITS,
            None => &[],
        }
    }
}

/// Every part type that comes with the engine. A new one is a module with its description, and a line here.
const PARTS: &[&Part] = &[
    &uno::PART,
    &uno::CHIP,
    &resistor::PART,
    &led::PART,
    &button::SMALL,
    &button::LARGE,
    &potentiometer::ROTARY,
    &potentiometer::SLIDE,
    &slide_switch::PART,
    &rgb_led::PART,
    &buzzer::PART,
    &servo::PART,
    &breadboard::HALF,
    &breadboard::FULL,
    &breadboard::MINI,
];

/// The descriptions of the parts that come with the engine.
pub fn parts() -> &'static [&'static Part] {
    PARTS
}

/// The description of a part type; `None` if it does not come with the engine.
pub fn describe(kind: &str) -> Option<&'static Part> {
    PARTS.iter().find(|part| part.kind == kind).copied()
}

/// What a model is and how far it is to be believed. A window shows it.
#[derive(Debug)]
pub struct ModelCard {
    pub equations: &'static str,
    pub units: &'static str,
    pub assumptions: &'static str,
    pub valid_range: &'static str,
    pub not_modelled: &'static str,
    /// Name, value and source, or the word "estimated".
    pub parameters: &'static [(&'static str, &'static str, &'static str)],
    /// What it stands unless the project says something else ([`limits`]).
    pub limits: &'static [Limit],
    pub validation: Validation,
}

/// How much a part stands: an attribute that a person can change (eon-prova-spec, docs/project.md, "Limits").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// Its name in the project. The value is any number above 0.
    pub attribute: &'static str,
    pub default: f64,
    /// `A`, `V` or `W`.
    pub unit: &'static str,
    /// Where the default comes from, or "estimated" and by what.
    pub source: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validation {
    NotValidated,
    /// Checked against a closed formula or the rule that it states.
    Analytic,
    /// Voltages and currents agree with ngspice to this relative difference.
    Ngspice {
        tolerance: &'static str,
    },
}

/// The card of a part type; `None` for bare chips and types that are not built in.
pub fn model_card(kind: &str) -> Option<&'static ModelCard> {
    describe(kind)?.card
}

/// The limits of a part type with their defaults; none for a type that is not built in.
///
/// The simulation itself warns about `max_watts`, about `max_reverse_volts` and `max_pin_amps`, and about the
/// `max_amps` of an LED and a button. The others are for sums of several currents, which it does not reckon:
/// `max_chip_amps`, `max_5v_amps` and `max_3v3_amps` of a board and the `max_amps` of one strip of a breadboard.
/// A host compares them with its meters ([`crate::Simulation::limit`]).
pub fn limits(kind: &str) -> &'static [Limit] {
    describe(kind).map_or(&[], Part::limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Circuit, LoadError, Options, PartLibrary, PartSpec, Simulation};

    #[test]
    fn every_part_has_a_card_with_a_source_for_each_number() {
        for part in parts() {
            let kind = part.kind;
            // A bare chip is no model of its own.
            if kind == "atmega328p" {
                assert!(model_card(kind).is_none());
                continue;
            }
            let card = model_card(kind).unwrap();
            let words = [
                card.equations,
                card.units,
                card.assumptions,
                card.valid_range,
                card.not_modelled,
            ];
            assert!(words.iter().all(|w| !w.is_empty()), "{kind}");
            assert!(!card.parameters.is_empty(), "{kind}");
            assert!(card.parameters.iter().all(|p| !p.2.is_empty()), "{kind}");
        }
    }

    /// Types without a limit that the simulation could watch. What a servo does not stand is too much voltage,
    /// and nothing tells that yet.
    const WITHOUT: [&str; 1] = ["servo"];

    #[test]
    fn every_type_has_its_limits_and_the_part_uses_each_of_them() {
        let library = PartLibrary::standard();
        let load = |kind: &str, attrs: &[(&str, f64)]| {
            let part = PartSpec::new("p", kind);
            let part = attrs.iter().fold(part, |p, (name, n)| p.with(name, *n));
            let circuit = Circuit {
                parts: vec![part],
                ..Circuit::default()
            };
            Simulation::new(&circuit, &library, &Options::default())
        };
        for kind in library.kinds() {
            let rows = limits(kind);
            assert_eq!(rows.is_empty(), WITHOUT.contains(&kind), "{kind}");
            let (plain, _) = load(kind, &[]).unwrap();
            for row in rows {
                let name = row.attribute;
                assert!(name.starts_with("max_") && row.default > 0.0, "{name}");
                let unit = [("_amps", "A"), ("_volts", "V"), ("_watts", "W")];
                assert!(unit.iter().any(|u| name.ends_with(u.0) && row.unit == u.1));
                assert!(!row.source.is_empty());
                assert_eq!(plain.limit("p", name), Some(row.default), "{kind} {name}");
                for good in [f64::from_bits(1), 3.5, f64::MAX] {
                    let (changed, notices) = load(kind, &[(name, good)]).unwrap();
                    assert_eq!(changed.limit("p", name), Some(good), "{kind} {name}");
                    assert_eq!(notices, [], "{kind} {name}");
                }
                for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY] {
                    let wrong = LoadError::Attribute {
                        part: "p".into(),
                        name: name.into(),
                    };
                    let refused = load(kind, &[(name, bad)]).err();
                    assert_eq!(refused, Some(wrong), "{kind} {name} {bad}");
                }
            }
            assert_eq!(plain.limit("p", "max_nothing"), None);
            assert_eq!(plain.limit("q", "max_amps"), None);
        }
        assert_eq!(limits("unsupported"), []);
    }
}
