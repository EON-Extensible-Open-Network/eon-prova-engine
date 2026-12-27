// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `slide-switch`: pins `1`, `2` (the common one) and `3`. Element 0 joins `2` to `1` and element 1 joins `2`
//! to `3`, their currents positive from `2`. The attribute `position` says which of them is closed at the
//! start: `left` (element 0, the default) or `right`. The control `position` moves it while it runs: 0 is
//! `left`, anything else `right`. It breaks before it makes, so `1` is never joined to `3`. `bounce` changes
//! nothing here.

use super::{Limit, ModelCard, Part, Pins, Property, Validation, What};
use crate::kernel::{Behaviour, Causes, Conductor, Ctx, Delay, ElementSpec, PartSpec};
use crate::{Builder, LoadError};
use eon_prova_time::Span;

/// Closed.
const OHMS: f64 = 0.1;
/// How long both contacts are open while the slider moves.
const BREAK: Delay = Delay::new(Span::from_ms(1));

/// As a mean between two view closings, whatever its direction.
const AMPS: Limit = Limit {
    attribute: "max_amps",
    default: 0.3,
    unit: "A",
    source: "estimated: small slide switches are usually rated 0.3 A",
};

pub(super) const CARD: ModelCard = ModelCard {
    equations: "closed contact: i = v / R; open contact: i = 0",
    units: "V, A, ohm, s",
    assumptions: "the slider opens the closed contact one nanosecond after the control changes, \
        and closes the other one 1 ms later",
    valid_range: "currents that the circuit around it limits",
    not_modelled: "contact bounce (whatever `bounce` says), wear, the travel of the slider, \
        damage: too much current is told and nothing breaks",
    parameters: &[
        (
            "contact resistance",
            "100 milliohm",
            "estimated: a usual datasheet limit for a new small slide switch",
        ),
        ("time with both contacts open", "1 ms", "estimated"),
    ],
    limits: &[AMPS],
    validation: Validation::Analytic,
};

pub(super) const PART: Part = Part {
    kind: "slide-switch",
    build,
    card: Some(&CARD),
    pins: Pins::Named(&["1", "2", "3"]),
    properties: &[
        Property::new("position", What::Choice(&["left", "right"])).live(),
        Property::new(
            "bounce",
            What::Number {
                default: 0.0,
                least: 0.0,
                most: 1.0,
                unit: "",
            },
        )
        .idle(),
    ],
    views: &[],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    let right = part.choice("position")? == "right";
    part.number("bounce")?;
    let most = part.limit(&AMPS)?;
    let pins = part.pins();
    let contacts = [(0, !right), (2, right)].map(|(to, closed)| ElementSpec {
        most_amps: Some(most),
        ..ElementSpec::new(Conductor::Switch { ohms: OHMS, closed }, 1, to)
    });
    let slider = Box::new(Slider { right });
    let switch = PartSpec::behaviour(part.id(), pins, slider);
    let position = f64::from(u8::from(right));
    part.add(switch.elements(contacts.into()).controls(vec![position]));
    part.control("position", "", 0);
    Ok(())
}

/// Where the slider is, or goes to.
#[derive(Clone)]
struct Slider {
    right: bool,
}

impl Behaviour for Slider {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        // A move that comes while the last one is under way starts the break again.
        let moved = why.control(0) && (ctx.control(0) != 0.0) != self.right;
        if moved {
            self.right = !self.right;
            for contact in 0..2 {
                ctx.set_element(contact, 0.0, Delay::MIN);
            }
            ctx.wake(0, BREAK);
        } else if why.timer(0) {
            ctx.set_element(u16::from(self.right), 1.0, Delay::MIN);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}
