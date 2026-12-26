// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Meters for a whole circuit: who gives, who takes, how much and in what rhythm (docs/architecture.md,
//! section 5.6). The kernel adds up; here is what it adds up, and the names of the project.
//!
//! Nothing is counted twice: every current that leaves a board through a header pin or enters it, and every
//! element between two pins. So what all of them give is what all of them take. The two are never made to
//! agree: the current of a signal pin and those of the elements come from the solver on their own. Only
//! that of a rail is by definition what everything else on its net takes.

use crate::Simulation;
use eon_prova_kernel::{MeterError, MeterReading, MeterSpec, NetIx, PinRef, Slice};
use eon_prova_time::{SimTime, Span};
use std::collections::{BTreeMap, BTreeSet};

/// What a meter looks at.
///
/// An element has two ends, always. A part with more pins has several elements with a meter each, and its
/// power is their sum; a button has one contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Metered {
    /// Element `number` of a part. Current from the pin `from` to the pin `to` is positive, and the volts are
    /// those of `from` above `to`. A resistor or an LED takes.
    Element {
        part: String,
        number: u16,
        from: String,
        to: String,
    },
    /// A signal pin of a board, or a pin of a chip that is a part of its own. Current out of it is positive.
    /// What is lost inside the chip is not in it: the pin gives what leaves it.
    Pin(PinRef),
    /// The pins of one rail that wires are on, together: they are one piece of metal. Current out of them is
    /// positive, so ground takes current, and no power, for it is at 0 V. If the rails of two boards are
    /// joined it is both; how they share it is not known.
    Supply(Vec<PinRef>),
}

/// What all meters give and take together.
#[derive(Clone, Debug, PartialEq)]
pub struct Power {
    pub at: SimTime,
    /// Watts at `at`. Neither is negative.
    pub gives: f64,
    pub takes: f64,
    /// The window of the meters, and the mean watts in it: 0 while it has no length.
    pub from: SimTime,
    pub to: SimTime,
    pub mean_gives: f64,
    pub mean_takes: f64,
    /// Boards that use power themselves, for the chip, the USB part and the power light. How much is not
    /// modelled: it is in no sum here and no meter shows it.
    pub unknown: Vec<String>,
}

impl Simulation {
    /// A window for people: two turns of a sketch that blinks once in two seconds. In a shorter one its mean
    /// current would swing between nothing and all.
    pub const METER_WINDOW: Span = Span::from_secs(4);

    /// From now on meters add up what flows in the whole circuit; those of before are gone. They change
    /// nothing in it, and cost nothing as long as nobody asks for them.
    ///
    /// `window` is from 100 ms to 1 000 s. The figures of the window are those of its last hundred equal
    /// slices that are over.
    pub fn start_meters(&mut self, window: Span) -> Result<(), MeterError> {
        let (metered, specs) = self
            .all_meters()
            .into_iter()
            .unzip::<_, _, Vec<_>, Vec<_>>();
        self.kernel.start_meters(&specs, window)?;
        self.metered = metered;
        Ok(())
    }

    pub fn stop_meters(&mut self) {
        self.kernel.stop_meters();
        self.metered.clear();
    }

    /// What there is a meter for, by the id of the part, and the same until they are started again: header pins
    /// that a wire of the project names, rails with such a pin, and all elements.
    pub fn meters(&self) -> &[Metered] {
        &self.metered
    }

    /// The meter at this place in [`Simulation::meters`].
    pub fn meter(&self, number: usize) -> Option<MeterReading> {
        self.kernel.meter(number)
    }

    /// Appends the current of a meter over the window, and since then until now as the last slice.
    pub fn curve(&self, number: usize, out: &mut Vec<Slice>) {
        self.kernel.curve(number, out);
    }

    /// `None`: there are no meters.
    pub fn power(&self) -> Option<Power> {
        let first = self.meter(0)?;
        let mut power = Power {
            at: first.at,
            gives: 0.0,
            takes: 0.0,
            from: first.window.from,
            to: first.window.to,
            mean_gives: 0.0,
            mean_takes: 0.0,
            unknown: self.names.boards.iter().cloned().collect(),
        };
        for (number, metered) in self.metered.iter().enumerate() {
            let reading = self.meter(number)?;
            let takes = matches!(metered, Metered::Element { .. });
            let watts = reading.volts * reading.amps * if takes { -1.0 } else { 1.0 };
            power.gives += watts.max(0.0);
            power.takes += (-watts).max(0.0);
            power.mean_gives += reading.window.watts_given().unwrap_or(0.0);
            power.mean_takes += reading.window.watts_taken().unwrap_or(0.0);
        }
        Some(power)
    }

    fn all_meters(&self) -> Vec<(Metered, MeterSpec)> {
        let kernel = &self.kernel;
        // By the part, pins before supplies before elements, and by their number in the part.
        let mut found: BTreeMap<(String, u8, u16), (Metered, MeterSpec)> = BTreeMap::new();
        let mut rails: BTreeMap<NetIx, Vec<&PinRef>> = BTreeMap::new();
        let mut signals = BTreeSet::new();
        // A wire to an inside of a board is none of a project.
        for pin in self.wired.iter().filter(|pin| !pin.part.contains('/')) {
            let Some((part, number)) = self.place(pin) else {
                continue;
            };
            let Some(net) = kernel.net(part, number) else {
                continue;
            };
            if kernel.holds(part, number) {
                rails.entry(net).or_default().push(pin);
                continue;
            }
            let pins = if self.names.boards.contains(&pin.part) {
                let main = self.names.same.get(pin).unwrap_or(pin);
                if !signals.insert(main) {
                    continue;
                }
                let inner = self.behind.get(main).into_iter().flatten();
                inner.filter_map(|pin| self.place(pin)).collect()
            } else if kernel
                .inside(part)
                .is_some_and(|(elements, acts)| acts && elements == 0)
            {
                vec![(part, number)]
            } else {
                continue;
            };
            let spec = MeterSpec::Pins {
                net,
                pins,
                into: false,
            };
            let key = (pin.part.clone(), 0, number);
            found.insert(key, (Metered::Pin(pin.clone()), spec));
        }
        for (net, pins) in rails {
            let on = self.headers.get(&net).into_iter().flatten();
            // What a board's own parts take from its supplies stays on it, and is not known.
            let others = on.filter(|pin| !self.names.supplies.contains(pin));
            let spec = MeterSpec::Pins {
                net,
                pins: others.filter_map(|pin| self.place(pin)).collect(),
                into: true,
            };
            let number = self.place(pins[0]).map_or(0, |place| place.1);
            let key = (pins[0].part.clone(), 1, number);
            let pins = pins.into_iter().cloned().collect();
            found.insert(key, (Metered::Supply(pins), spec));
        }
        for part in kernel.parts() {
            let elements = kernel.inside(part).map_or(0, |inside| inside.0);
            for number in 0..elements {
                let Some(ends) = kernel.ends(part, number) else {
                    continue;
                };
                let [from, to] = ends.map(|pin| kernel.pin_name(part, pin).to_owned());
                let id = kernel.id_of(part);
                let metered = Metered::Element {
                    part: id.to_owned(),
                    number,
                    from,
                    to,
                };
                let key = (id.to_owned(), 2, number);
                found.insert(key, (metered, MeterSpec::Element(part, number)));
            }
        }
        found.into_values().collect()
    }
}
