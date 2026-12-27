// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The card of `arduino-uno-r3`, for what of it is a model of voltages: the analog converter. The board itself
//! is built in `src/uno.rs`.

use super::{ModelCard, Validation};

pub(super) const CARD: ModelCard = ModelCard {
    equations: "ADC: code = floor(v * 1024 / Vref), held to 0 to 1023; v is sampled 1.5 steps of the ADC clock \
        after the start of a conversion, 13.5 for the first",
    units: "V, codes of 10 bit",
    assumptions: "Vref is the supply of the chip, 1.1 V or the AREF pin; a pin that nothing drives gives each \
        conversion its own voltage, 0 to the supply, from the seed",
    valid_range: "A0 to A5, against AVCC, 1.1 V and a driven AREF",
    not_modelled: "noise, offset, gain and linearity errors; the resistance of the source and the sample and hold \
        capacitor, so no crosstalk between channels; a source on AREF shorted to the reference inside and AREF as \
        an output of it; settling after a change of reference; the wait for the next edge of the ADC clock \
        before a conversion starts; auto trigger other than free running; the temperature sensor follows no \
        temperature",
    parameters: &[
        (
            "internal reference",
            "1.1 V",
            "ATmega328P datasheet, typical; a real chip has 1.0 to 1.2 V",
        ),
        (
            "AREF with nothing on it",
            "0 V",
            "ATmega328P datasheet, 28.8: 32 kilohm to ground inside",
        ),
        (
            "temperature sensor",
            "0.378125 V",
            "the value of avr8js 0.21.1 for 25 degrees C",
        ),
    ],
    validation: Validation::Analytic,
};
