// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `breadboard-half`, `breadboard-full` and `breadboard-mini`: metal only. A hole is the column and the row,
//! `10a`; a hole of a rail is `tp.`, `tn.`, `bp.` or `bn.` and its number (eon-prova-spec, docs/wokwi.md).

use super::{Limit, ModelCard, Part, Pins, Validation};
use crate::{Builder, LoadError};

/// Of one strip or rail. The kernel does not know the currents inside a net, so a host reckons them.
const AMPS: Limit = Limit {
    attribute: "max_amps",
    default: 2.0,
    unit: "A",
    source: "BusBoard BB400 datasheet, a half board: 36 V, 2 A",
};
/// The other sizes, of which no maker's document was read.
const AMPS_AS_HALF: Limit = Limit {
    source: "estimated: as BB400",
    ..AMPS
};

pub(super) const HALF_CARD: ModelCard = ModelCard {
    equations: "none: joints of metal",
    units: "holes",
    assumptions: "in a column a to e are one strip and f to j another; each rail is one strip from end to end",
    valid_range: "steady and slow signals",
    not_modelled: "contact resistance, capacitance between strips, a rail that is split in the middle, \
        damage",
    parameters: &[
        ("columns", "30", "estimated: the usual board of 400 points"),
        ("holes of each rail", "25", "estimated: the usual board of 400 points"),
    ],
    limits: &[AMPS],
    validation: Validation::Analytic,
};

pub(super) const FULL_CARD: ModelCard = ModelCard {
    equations: "none: joints of metal",
    units: "holes",
    assumptions: "in a column a to e are one strip and f to j another; each rail is one strip from end to end",
    valid_range: "steady and slow signals",
    not_modelled: "contact resistance, capacitance between strips, a rail that is split in the middle, \
        damage",
    parameters: &[
        ("columns", "63", "estimated: the usual board of 830 points"),
        ("holes of each rail", "50", "estimated: the usual board of 830 points"),
    ],
    limits: &[AMPS_AS_HALF],
    validation: Validation::Analytic,
};

pub(super) const MINI_CARD: ModelCard = ModelCard {
    equations: "none: joints of metal",
    units: "holes",
    assumptions: "in a column a to e are one strip and f to j another; each rail is one strip from end to end",
    valid_range: "steady and slow signals",
    not_modelled: "contact resistance, capacitance between strips, a rail that is split in the middle, \
        damage",
    parameters: &[
        ("columns", "17", "estimated: the usual board of 170 points"),
        ("holes of each rail", "0", "estimated: the usual board of 170 points has no rails"),
    ],
    limits: &[AMPS_AS_HALF],
    validation: Validation::Analytic,
};

/// Columns, and holes of each rail.
const HALF_SIZE: (u16, u16) = (30, 25);
const FULL_SIZE: (u16, u16) = (63, 50);
const MINI_SIZE: (u16, u16) = (17, 0);

const fn part(
    kind: &'static str,
    build: fn(&mut Builder<'_>) -> Result<(), LoadError>,
    card: &'static ModelCard,
    pins: fn() -> Vec<String>,
) -> Part {
    Part {
        kind,
        build,
        card: Some(card),
        pins: Pins::Rule(pins),
        properties: &[],
        views: &[],
    }
}

pub(super) const HALF: Part = part(
    "breadboard-half",
    |b| add(b, HALF_SIZE),
    &HALF_CARD,
    || strips(HALF_SIZE).concat(),
);
pub(super) const FULL: Part = part(
    "breadboard-full",
    |b| add(b, FULL_SIZE),
    &FULL_CARD,
    || strips(FULL_SIZE).concat(),
);
pub(super) const MINI: Part = part(
    "breadboard-mini",
    |b| add(b, MINI_SIZE),
    &MINI_CARD,
    || strips(MINI_SIZE).concat(),
);

/// The holes that are one piece: five of a column on each side of the gap, and each rail. In this order
/// they are the pins.
fn strips((columns, rail): (u16, u16)) -> Vec<Vec<String>> {
    let mut strips = Vec::new();
    for column in 1..=columns {
        for rows in ["abcde", "fghij"] {
            strips.push(rows.chars().map(|row| format!("{column}{row}")).collect());
        }
    }
    if rail > 0 {
        for name in ["tp", "tn", "bp", "bn"] {
            strips.push((1..=rail).map(|n| format!("{name}.{n}")).collect());
        }
    }
    strips
}

fn add(board: &mut Builder<'_>, size: (u16, u16)) -> Result<(), LoadError> {
    // The default is the same for every size; only its source differs.
    board.limit(&AMPS)?;
    let mut pins = Vec::new();
    let mut joins = Vec::new();
    for strip in strips(size) {
        let first = pins.len() as u16;
        joins.push((first..first + strip.len() as u16).collect());
        pins.extend(strip);
    }
    board.add_metal(pins, joins);
    Ok(())
}
