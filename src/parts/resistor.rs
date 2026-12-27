// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `resistor`: pins `1` and `2`, attributes `ohms` and `max_watts`. Its current is element 0, positive from `1` to `2`.

use super::{Limit, ModelCard, Part, Pins, Property, Validation, What};
use crate::kernel::{Conductor, ElementSpec, Heat};
use crate::{Builder, LoadError};

const WATTS: Limit = Limit {
    attribute: "max_watts",
    default: 0.25,
    unit: "W",
    source: "estimated: the ordinary resistor with wires is sold for a quarter of a watt",
};

pub(super) const CARD: ModelCard = ModelCard {
    equations: "i = v / R",
    units: "V, A, ohm",
    assumptions: "R does not change with voltage, temperature or time",
    valid_range: "1 milliohm to 1 teraohm",
    not_modelled:
        "tolerance, noise, warming and damage: too much power is told and nothing breaks; \
        parasitic capacitance and inductance",
    parameters: &[(
        "ohms, default",
        "1000",
        "the default of the Wokwi resistor (eon-prova-spec, docs/wokwi.md)",
    )],
    limits: &[WATTS],
    validation: Validation::Ngspice { tolerance: "1e-4" },
};

pub(super) const PART: Part = Part {
    kind: "resistor",
    build,
    card: Some(&CARD),
    pins: Pins::Named(&["1", "2"]),
    properties: &[Property::new(
        "ohms",
        What::Number {
            default: 1000.0,
            least: 1e-3,
            most: 1e12,
            unit: "ohm",
        },
    )],
    views: &[],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let ohms = part.number("ohms")?;
    let watts = part.limit(&WATTS)?;
    part.add_rated(ElementSpec {
        most_heat: Some(Heat { watts, ohms }),
        ..ElementSpec::new(Conductor::Resistor(ohms), 0, 1)
    });
    Ok(())
}
