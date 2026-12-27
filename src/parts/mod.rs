// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The parts that are not boards, one module each with its model card (docs/architecture.md, sections 5.1
//! and 5.3). Each is metal and elements of the kernel; only the button and the potentiometers have a behaviour,
//! which moves the switch or the wiper. `uno` is only a card: the board is built in `src/uno.rs`.

pub(crate) mod breadboard;
pub(crate) mod button;
pub(crate) mod led;
pub(crate) mod potentiometer;
pub(crate) mod resistor;
mod uno;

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
    pub validation: Validation,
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
    match kind {
        "arduino-uno-r3" => Some(&uno::CARD),
        "potentiometer" | "slide-potentiometer" => Some(&potentiometer::CARD),
        "resistor" => Some(&resistor::CARD),
        "led" => Some(&led::CARD),
        "pushbutton" | "pushbutton-6mm" => Some(&button::CARD),
        "breadboard-half" => Some(&breadboard::HALF_CARD),
        "breadboard-full" => Some(&breadboard::FULL_CARD),
        "breadboard-mini" => Some(&breadboard::MINI_CARD),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_has_a_card_with_a_source_for_each_number() {
        for kind in [
            "arduino-uno-r3",
            "potentiometer",
            "slide-potentiometer",
            "resistor",
            "led",
            "pushbutton",
            "pushbutton-6mm",
            "breadboard-half",
            "breadboard-full",
            "breadboard-mini",
        ] {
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
        assert!(model_card("atmega328p").is_none());
    }
}
