// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The card of `arduino-uno-r3`, for what of it is a model of voltages, the analog converter, and its limits. The board itself
//! is built in `src/uno.rs`.

use super::{Limit, ModelCard, Part, Pins, Property, Validation, What};

const MAXIMUM: &str = "ATmega328P datasheet, Absolute Maximum Ratings";
pub(crate) const PIN_AMPS: Limit = Limit {
    attribute: "max_pin_amps",
    default: 0.04,
    unit: "A",
    source: MAXIMUM,
};
/// Through its supply pins.
pub(crate) const CHIP_AMPS: Limit = Limit {
    attribute: "max_chip_amps",
    default: 0.2,
    unit: "A",
    source: MAXIMUM,
};
/// What everything on the board and on its `5V` takes together, since it is fed by USB.
pub(crate) const USB_AMPS: Limit = Limit {
    attribute: "max_5v_amps",
    default: 0.5,
    unit: "A",
    source: "Arduino Uno R3, schematic: the fuse at the USB socket holds 500 mA",
};
pub(crate) const LOW_AMPS: Limit = Limit {
    attribute: "max_3v3_amps",
    default: 0.05,
    unit: "A",
    source: "Arduino Uno R3, technical specifications: 50 mA for the 3.3V pin",
};

/// Of a bare `atmega328p`, which has no card.
pub(super) const CHIP_LIMITS: &[Limit] = &[PIN_AMPS];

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
        temperature; damage: too much current is told and nothing breaks",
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
    limits: &[PIN_AMPS, CHIP_AMPS, USB_AMPS, LOW_AMPS],
    validation: Validation::Analytic,
};

const CLOCK_HZ: Property = Property::new(
    "clock_hz",
    What::Number {
        default: 16e6,
        least: 32e3,
        most: 32e6,
        unit: "Hz",
    },
);
const CLOCK_PPM: Property = Property::new(
    "clock_ppm",
    What::Number {
        default: 0.0,
        least: -200e3,
        most: 200e3,
        unit: "ppm",
    },
);

pub(super) const PART: Part = Part {
    kind: "arduino-uno-r3",
    build: crate::uno::build,
    card: Some(&CARD),
    pins: Pins::Rule(|| crate::uno::header().into_iter().map(|p| p.name).collect()),
    properties: &[
        Property::new("power", What::Choice(&["usb"])).idle(),
        // "auto" follows the program; a number behaves as a monitor that is set to it.
        Property::new(
            "baud",
            What::NumberOr {
                word: "auto",
                least: 50.0,
                most: 2_000_000.0,
                unit: "Bd",
            },
        ),
        CLOCK_HZ,
        CLOCK_PPM,
    ],
    views: &[],
};

pub(super) const CHIP: Part = Part {
    kind: "atmega328p",
    build: |chip| chip.add_atmega328p(""),
    card: None,
    pins: Pins::Rule(crate::atmega328p::pin_names),
    properties: &[CLOCK_HZ, CLOCK_PPM],
    views: &[],
};
