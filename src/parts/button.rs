// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `pushbutton-6mm` and `pushbutton`: the legs `1.l`, `1.r`, `2.l` and `2.r`; the two of a number are one piece
//! of metal. A switch joins 1 and 2; it is element 0, its current positive from 1 to 2. The control
//! `pressed` closes it unless it is 0. Attributes `color`, `key` and `bounce` change nothing here.

use super::{Limit, ModelCard, Validation};
use crate::kernel::{
    Behaviour, Causes, Conductor, Ctx, Delay, ElementSpec, PartSpec, PinRole, PinSpec,
};
use crate::{Builder, LoadError};

/// Closed, from leg 1 to leg 2.
const OHMS: f64 = 0.1;

/// As a mean between two view closings, whatever its direction.
const AMPS: Limit = Limit {
    attribute: "max_amps",
    default: 0.05,
    unit: "A",
    source: "estimated: the usual rating of a small tactile switch is 50 mA",
};

pub(super) const CARD: ModelCard = ModelCard {
    equations: "pressed: i = v / R; released: i = 0",
    units: "V, A, ohm",
    assumptions: "the contact closes and opens cleanly, one nanosecond after the control changes",
    valid_range: "currents that the circuit around it limits",
    not_modelled: "contact bounce (whatever `bounce` says), wear, travel and force, \
        damage: too much current is told and nothing breaks",
    parameters: &[(
        "contact resistance",
        "100 milliohm",
        "estimated: the usual datasheet limit for a new 6 mm tactile switch",
    )],
    limits: &[AMPS],
    validation: Validation::Analytic,
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    part.text("color", "")?;
    part.text("key", "")?;
    part.number("bounce", 0.0, 0.0, 1.0)?;
    let pins = ["1.l", "1.r", "2.l", "2.r"].map(|name| PinSpec {
        name: name.into(),
        role: PinRole::Io,
        sense: None,
    });
    let contact = ElementSpec {
        most_amps: Some(part.limit(&AMPS)?),
        ..ElementSpec::new(
            Conductor::Switch {
                ohms: OHMS,
                closed: false,
            },
            0,
            2,
        )
    };
    let button = PartSpec::behaviour(part.id(), pins.into(), Box::new(Button));
    let button = button.joined(vec![vec![0, 1], vec![2, 3]]);
    part.add(button.elements(vec![contact]).controls(vec![0.0]));
    part.control("pressed", "", 0);
    part.ends(["1.l", "2.l"]);
    Ok(())
}

#[derive(Clone)]
struct Button;

impl Behaviour for Button {
    fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
        ctx.set_element(0, ctx.control(0), Delay::MIN);
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(Button)
    }
}
