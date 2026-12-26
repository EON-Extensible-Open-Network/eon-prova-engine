// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `led`: pins `A` and `C`, attributes `color` and `light_color`. A colour that has no junction of its own
//! gets that of a near one and a [`crate::Notice::UnknownColor`]. Its current is element 0, positive from
//! `A` to `C`; the light follows the ampere-seconds of it.

use super::{ModelCard, Validation};
use crate::kernel::{Conductor, Junction};
use crate::{Builder, LoadError};

/// More than this as a mean between two view closings is reported.
const MOST_AMPS: f64 = 0.02;
/// More than this in reverse is reported: below the rated 5 V, so that a pin of 5 V is found, and above
/// what a second LED the other way round can hold it to.
const MOST_REVERSE: f64 = 4.0;
const EMISSION: f64 = 2.0;
const OHMS: f64 = 12.0;

pub(super) const CARD: ModelCard = ModelCard {
    equations: "i = Is * (exp(vj / (n * Vt)) - 1), v = vj + i * Rs, Vt = k * 300.15 K / q",
    units: "V, A, ohm",
    assumptions: "27 degrees C; the light is proportional to the mean current",
    valid_range: "forward currents from 1 uA to about 100 mA",
    not_modelled: "temperature, capacitance, reverse breakdown, spread between parts, damage",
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
        ("maximum mean current", "20 mA", "estimated"),
        (
            "reverse voltage that is reported",
            "4 V",
            "estimated: the usual rating is 5 V",
        ),
    ],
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

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let given = part.text("color", "red")?;
    let (color, own) = junction_of(given);
    if !own {
        part.unknown_color(given, color);
    }
    // Only changes how it is drawn.
    part.text("light_color", "")?;
    // The junction current that leaves 20 mA * Rs less than the forward voltage, at 20 mA.
    let saturation = match color {
        "yellow" => 4.8476e-18,
        "green" => 7.0143e-19,
        "blue" | "white" => 1.3478e-25,
        _ => 3.3502e-17,
    };
    let junction = Junction {
        saturation,
        emission: EMISSION,
        ohms: OHMS,
        breakdown: None,
    };
    let what = Conductor::Junction(junction);
    part.add_rated(["A", "C"], what, Some(MOST_AMPS), Some(MOST_REVERSE));
    Ok(())
}
