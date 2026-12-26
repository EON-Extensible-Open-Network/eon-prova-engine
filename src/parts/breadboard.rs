// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `breadboard-half`, `breadboard-full` and `breadboard-mini`: metal only. A hole is the column and the row,
//! `10a`; a hole of a rail is `tp.`, `tn.`, `bp.` or `bn.` and its number (eon-prova-spec, docs/wokwi.md).

#![allow(
    clippy::unnecessary_wraps,
    reason = "every type is built by such a function"
)]

use super::{ModelCard, Validation};
use crate::{Builder, LoadError};

pub(super) const HALF_CARD: ModelCard = ModelCard {
    equations: "none: joints of metal",
    units: "holes",
    assumptions: "in a column a to e are one strip and f to j another; each rail is one strip from end to end",
    valid_range: "steady and slow signals",
    not_modelled: "contact resistance, capacitance between strips, a rail that is split in the middle",
    parameters: &[
        ("columns", "30", "estimated: the usual board of 400 points"),
        ("holes of each rail", "25", "estimated: the usual board of 400 points"),
    ],
    validation: Validation::Analytic,
};

pub(super) const FULL_CARD: ModelCard = ModelCard {
    equations: "none: joints of metal",
    units: "holes",
    assumptions: "in a column a to e are one strip and f to j another; each rail is one strip from end to end",
    valid_range: "steady and slow signals",
    not_modelled: "contact resistance, capacitance between strips, a rail that is split in the middle",
    parameters: &[
        ("columns", "63", "estimated: the usual board of 830 points"),
        ("holes of each rail", "50", "estimated: the usual board of 830 points"),
    ],
    validation: Validation::Analytic,
};

pub(super) const MINI_CARD: ModelCard = ModelCard {
    equations: "none: joints of metal",
    units: "holes",
    assumptions: "in a column a to e are one strip and f to j another; each rail is one strip from end to end",
    valid_range: "steady and slow signals",
    not_modelled: "contact resistance, capacitance between strips, a rail that is split in the middle",
    parameters: &[
        ("columns", "17", "estimated: the usual board of 170 points"),
        ("holes of each rail", "0", "estimated: the usual board of 170 points has no rails"),
    ],
    validation: Validation::Analytic,
};

pub(crate) fn half(board: &mut Builder<'_>) -> Result<(), LoadError> {
    add(board, 30, 25);
    Ok(())
}

pub(crate) fn full(board: &mut Builder<'_>) -> Result<(), LoadError> {
    add(board, 63, 50);
    Ok(())
}

pub(crate) fn mini(board: &mut Builder<'_>) -> Result<(), LoadError> {
    add(board, 17, 0);
    Ok(())
}

fn add(board: &mut Builder<'_>, columns: u16, rail: u16) {
    let mut pins = Vec::new();
    let mut joins = Vec::new();
    let mut strip = |names: Vec<String>| {
        let first = pins.len() as u16;
        joins.push((first..first + names.len() as u16).collect());
        pins.extend(names);
    };
    for column in 1..=columns {
        for rows in ["abcde", "fghij"] {
            strip(rows.chars().map(|row| format!("{column}{row}")).collect());
        }
    }
    if rail > 0 {
        for name in ["tp", "tn", "bp", "bn"] {
            strip((1..=rail).map(|n| format!("{name}.{n}")).collect());
        }
    }
    board.add_metal(pins, joins);
}
