// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `resistor`: pins `1` and `2`, attribute `ohms`. Its current is element 0, positive from `1` to `2`.

use super::{ModelCard, Validation};
use crate::kernel::Conductor;
use crate::{Builder, LoadError};

pub(super) const CARD: ModelCard = ModelCard {
    equations: "i = v / R",
    units: "V, A, ohm",
    assumptions: "R does not change with voltage, temperature or time",
    valid_range: "1 milliohm to 1 teraohm",
    not_modelled: "tolerance, noise, power rating, parasitic capacitance and inductance",
    parameters: &[(
        "ohms, default",
        "1000",
        "the default of the Wokwi resistor (eon-prova-spec, docs/wokwi.md)",
    )],
    validation: Validation::Ngspice { tolerance: "1e-4" },
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let ohms = part.number("ohms", 1000.0, 1e-3, 1e12)?;
    part.add_element(["1", "2"], Conductor::Resistor(ohms), None);
    Ok(())
}
