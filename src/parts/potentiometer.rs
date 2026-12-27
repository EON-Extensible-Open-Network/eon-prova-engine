// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `potentiometer` and `slide-potentiometer`: pins `GND`, `SIG` and `VCC`, attributes `ohms`, `position`, `max_watts` and, on
//! the slide one, `travel_m`, which changes nothing here. Two resistors: element 0 from `VCC` to `SIG` and
//! element 1 from `SIG` to `GND`, their currents positive downwards. The control `position` moves the wiper
//! while it runs: 0 is the end at `GND`, 1 the end at `VCC`.

use super::{Limit, ModelCard, Part, Pins, Property, Validation, What};
use crate::kernel::{Behaviour, Causes, Conductor, Ctx, Delay, ElementSpec, Heat, PartSpec};
use crate::{Builder, LoadError};

/// What stays between the wiper and an end that it touches.
const END_OHMS: f64 = 1.0;

/// Of the whole track. Each side of the wiper stands the same heat per ohm, so a short piece stands little.
const ROTARY_WATTS: Limit = Limit {
    attribute: "max_watts",
    default: 0.05,
    unit: "W",
    source: "Bourns PTV09 datasheet, 9 mm rotary: 0.05 W",
};
/// The same for the slide one, by its travel of 30 mm.
const SLIDE_WATTS: Limit = Limit {
    attribute: "max_watts",
    default: 0.2,
    unit: "W",
    source: "Bourns PTA datasheet, linear taper, 30 mm travel: 0.2 W",
};

/// The two differ in what they stand only.
const fn card(limits: &'static [Limit]) -> ModelCard {
    ModelCard {
    equations: "VCC to SIG: Re + (1 - p) * (R - 2 Re); SIG to GND: Re + p * (R - 2 Re); i = v / R of each",
    units: "V, A, ohm; p is the position, 0 to 1",
    assumptions: "a linear track; the wiper moves at once, one nanosecond after the control changes; \
        the track stands the same heat per ohm everywhere, also in the last ohm at an end",
    valid_range: "10 ohm to 100 megaohm, position 0 to 1",
    not_modelled: "logarithmic and other tapers, wiper contact resistance and noise, tolerance, temperature, \
        warming and damage: too much power is told and nothing breaks; parasitic capacitance, the travel of the slide one",
    parameters: &[
        (
            "ohms, default",
            "10000",
            "estimated: what eon-prova-core writes for a Wokwi potentiometer, which has no resistance",
        ),
        ("Re, resistance at each end", "1 ohm", "estimated"),
    ],
    limits,
    validation: Validation::Analytic,
    }
}

pub(super) const CARD: ModelCard = card(&[ROTARY_WATTS]);
pub(super) const SLIDE_CARD: ModelCard = card(&[SLIDE_WATTS]);

const OHMS: Property = Property::new(
    "ohms",
    What::Number {
        default: 10_000.0,
        least: 10.0,
        most: 1e8,
        unit: "ohm",
    },
);
const POSITION: Property = Property::new(
    "position",
    What::Number {
        default: 0.0,
        least: 0.0,
        most: 1.0,
        unit: "",
    },
)
.live();

const PINS: Pins = Pins::Named(&["GND", "SIG", "VCC"]);

pub(super) const ROTARY: Part = Part {
    kind: "potentiometer",
    build,
    card: Some(&CARD),
    pins: PINS,
    properties: &[OHMS, POSITION],
    views: &[],
};

pub(super) const SLIDE: Part = Part {
    kind: "slide-potentiometer",
    build: build_slide,
    card: Some(&SLIDE_CARD),
    pins: PINS,
    properties: &[
        OHMS,
        POSITION,
        Property::new(
            "travel_m",
            What::Number {
                default: 0.03,
                least: 0.0,
                most: 10.0,
                unit: "m",
            },
        )
        .idle(),
    ],
    views: &[],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    track(part, &ROTARY_WATTS)
}

pub(crate) fn build_slide(part: &mut Builder<'_>) -> Result<(), LoadError> {
    // Only changes how it is drawn.
    part.number("travel_m")?;
    track(part, &SLIDE_WATTS)
}

fn track(part: &mut Builder<'_>, most: &Limit) -> Result<(), LoadError> {
    let ohms = part.number("ohms")?;
    let watts = part.limit(most)?;
    let position = part.number("position")?;
    let pins = part.pins();
    let track = Heat { watts, ohms };
    let halves = [(2, 1), (1, 0)].into_iter().zip(halves(ohms, position));
    let elements = halves.map(|((a, b), ohms)| ElementSpec {
        most_heat: Some(track),
        ..ElementSpec::new(Conductor::Resistor(ohms), a, b)
    });
    let elements = elements.collect();
    let wiper = Box::new(Potentiometer { ohms });
    let track = PartSpec::behaviour(part.id(), pins, wiper);
    part.add(track.elements(elements).controls(vec![position]));
    part.control("position", "", 0);
    Ok(())
}

/// From `VCC` to `SIG` and from `SIG` to `GND`.
fn halves(ohms: f64, position: f64) -> [f64; 2] {
    let moved = ohms - 2.0 * END_OHMS;
    let position = position.clamp(0.0, 1.0);
    [
        END_OHMS + (1.0 - position) * moved,
        END_OHMS + position * moved,
    ]
}

#[derive(Clone)]
struct Potentiometer {
    ohms: f64,
}

impl Behaviour for Potentiometer {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.control(0) {
            for (element, ohms) in (0..).zip(halves(self.ohms, ctx.control(0))) {
                ctx.set_element(element, ohms, Delay::MIN);
            }
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}
