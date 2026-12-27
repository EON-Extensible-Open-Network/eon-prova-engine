// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `led`: pins `A` and `C`, attributes `color`, `light_color`, `max_amps` and `max_reverse_volts`. A colour that has no junction of its own
//! gets that of a near one and a [`crate::Notice::UnknownColor`]. Its current is element 0, positive from
//! `A` to `C`; the light follows the ampere-seconds of it.

use super::{Limit, ModelCard, Part, Pins, Property, Validation, What};
use crate::kernel::{Conductor, ElementSpec, Junction};
use crate::{Builder, LoadError};

/// As a mean between two view closings.
pub(super) const AMPS: Limit = Limit {
    attribute: "max_amps",
    default: 0.02,
    unit: "A",
    source: "Kingbright WP7113ID datasheet allows 30 mA; 20 mA is our choice",
};
/// Below the rated 5 V, so that a pin of 5 V is found, and above what a second LED the other way round can hold
/// it to.
pub(super) const REVERSE: Limit = Limit {
    attribute: "max_reverse_volts",
    default: 4.0,
    unit: "V",
    source:
        "Kingbright WP7113ID datasheet is rated 5 V; 4 V is our choice, so that a 5 V pin is found",
};
const EMISSION: f64 = 2.0;
const OHMS: f64 = 12.0;

pub(super) const CARD: ModelCard = ModelCard {
    equations: "i = Is * (exp(vj / (n * Vt)) - 1), v = vj + i * Rs, Vt = k * 300.15 K / q",
    units: "V, A, ohm",
    assumptions: "27 degrees C; the light is proportional to the mean current",
    valid_range: "forward currents from 1 uA to about 100 mA",
    not_modelled: "temperature, capacitance, reverse breakdown, spread between parts, \
        damage: too much current or voltage is told and nothing breaks",
    parameters: &[
        ("forward voltage at 20 mA, red", "2.0 V", "estimated"),
        ("forward voltage at 20 mA, yellow", "2.1 V", "estimated"),
        ("forward voltage at 20 mA, green", "2.2 V", "estimated"),
        (
            "forward voltage at 20 mA, blue and white",
            "3.0 V",
            "estimated",
        ),
        ("n", "2", "estimated"),
        (
            "Rs",
            "12 ohm",
            "estimated: with it a red LED has 1.9 V at 12.7 mA, as in design 14 (a)",
        ),
        ("Is", "from the forward voltage, n and Rs", "estimated"),
    ],
    limits: &[AMPS, REVERSE],
    validation: Validation::Ngspice { tolerance: "1e-4" },
};

/// The colour whose junction is taken for this text, and whether it is that colour itself. The project has
/// any CSS colour, and Wokwi's diagrams do too.
fn junction_of(text: &str) -> (&'static str, bool) {
    let name = text.to_ascii_lowercase();
    for own in ["red", "yellow", "green", "blue", "white"] {
        if name == own {
            return (own, true);
        }
    }
    let near = match name.as_str() {
        "orange" | "amber" | "gold" => "yellow",
        "lime" | "limegreen" | "lightgreen" | "darkgreen" => "green",
        "purple" | "violet" | "indigo" | "pink" | "hotpink" | "magenta" | "fuchsia" | "cyan"
        | "aqua" | "turquoise" | "lightblue" | "deepskyblue" | "navy" => "blue",
        "warmwhite" | "ivory" => "white",
        _ => "red",
    };
    (near, false)
}

/// The junction of a colour that has one of its own; any other word is red.
pub(super) fn junction(color: &str) -> Junction {
    // The junction current that leaves 20 mA * Rs less than the forward voltage, at 20 mA.
    let saturation = match color {
        "yellow" => 4.8476e-18,
        "green" => 7.0143e-19,
        "blue" | "white" => 1.3478e-25,
        _ => 3.3502e-17,
    };
    Junction {
        saturation,
        emission: EMISSION,
        ohms: OHMS,
        breakdown: None,
    }
}

pub(super) const PART: Part = Part {
    kind: "led",
    build,
    card: Some(&CARD),
    pins: Pins::Named(&["A", "C"]),
    properties: &[
        Property::new("color", What::Text("red")),
        Property::new("light_color", What::Text("")).idle(),
    ],
    views: &[],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let given = part.word("color")?;
    let (color, own) = junction_of(given);
    if !own {
        part.unknown_color(given, color);
    }
    // Only changes how it is drawn.
    part.word("light_color")?;
    let junction = junction(color);
    let element = ElementSpec {
        most_amps: Some(part.limit(&AMPS)?),
        most_reverse: Some(part.limit(&REVERSE)?),
        ..ElementSpec::new(Conductor::Junction(junction), 0, 1)
    };
    part.add_rated(element);
    Ok(())
}
