// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `rgb-led`: pins `R`, `G`, `B` and `COM`, attributes `common` (`anode`, the default, or `cathode`),
//! `max_amps` and `max_reverse_volts`. Three junctions, elements 0, 1 and 2 for red, green and blue, each the
//! one of an `led` of that colour. Their currents are positive from anode to cathode, whichever end is
//! common, and the light of each follows the ampere-seconds of its own. The limits are those of each
//! junction; which one is over them is told by the pins of the warning.

use super::{led, ModelCard, Part, Pins, Property, Validation, What};
use crate::kernel::{Conductor, ElementSpec, PartSpec};
use crate::{Builder, LoadError};

const COM: u16 = 3;

pub(super) const CARD: ModelCard = ModelCard {
    equations:
        "for each colour: i = Is * (exp(vj / (n * Vt)) - 1), v = vj + i * Rs, Vt = k * 300.15 K / q",
    units: "V, A, ohm",
    assumptions:
        "three separate junctions with one common end; 27 degrees C; the light of each colour is \
        proportional to the mean current through it",
    valid_range: "forward currents from 1 uA to about 100 mA",
    not_modelled:
        "temperature, capacitance, reverse breakdown, spread between parts, light of one die \
        reaching another, how the colours mix, a limit for the three together, \
        damage: too much current or voltage is told and nothing breaks",
    parameters: &[
        ("forward voltage at 20 mA, red", "2.0 V", "estimated"),
        ("forward voltage at 20 mA, green", "2.2 V", "estimated"),
        ("forward voltage at 20 mA, blue", "3.0 V", "estimated"),
        ("n", "2", "estimated"),
        ("Rs", "12 ohm", "estimated: as for `led`"),
        ("Is", "from the forward voltage, n and Rs", "estimated"),
    ],
    limits: &[led::AMPS, led::REVERSE],
    validation: Validation::NotValidated,
};

pub(super) const PART: Part = Part {
    kind: "rgb-led",
    build,
    card: Some(&CARD),
    pins: Pins::Named(&["R", "G", "B", "COM"]),
    properties: &[Property::new("common", What::Choice(&["anode", "cathode"]))],
    views: &[],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let anode = part.choice("common")? == "anode";
    let amps = part.limit(&led::AMPS)?;
    let reverse = part.limit(&led::REVERSE)?;
    let pins = part.pins();
    let dies = ["red", "green", "blue"].into_iter().zip(0..);
    let dies = dies.map(|(color, pin)| {
        let (a, b) = if anode { (COM, pin) } else { (pin, COM) };
        ElementSpec {
            most_amps: Some(amps),
            most_reverse: Some(reverse),
            ..ElementSpec::new(Conductor::Junction(led::junction(color)), a, b)
        }
    });
    let dies = dies.collect();
    let metal = PartSpec::metal(part.id(), pins, Vec::new());
    part.add(metal.elements(dies));
    Ok(())
}
