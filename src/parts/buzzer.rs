// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `buzzer`: a passive piezo disc, which sounds only while the voltage across it changes. A buzzer with its
//! own oscillator, which sounds at a steady voltage, is another part and is not here. Pins `1` (minus) and `2`
//! (plus), attributes `volume` and `max_amps`; the volume changes nothing electrical. Element 0 is a
//! resistor from `2` to `1`.
//!
//! Views: 0 is the frequency in hertz, 0 while it is silent; 1 is high while it sounds. Both come from the
//! times at which the voltage of `2` above `1` rises, so it sounds with its pins either way round.

use super::{Limit, ModelCard, Part, Pins, Property, Validation, View, What};
use crate::kernel::{
    Behaviour, Causes, Conductor, Ctx, Delay, ElementSpec, Level, Of, PartSpec, Sense, ViewWriter,
};
use crate::{Builder, LoadError};
use eon_prova_time::{SimTime, Span};

const OHMS: f64 = 1_000.0;
/// A change of the voltage across it that counts as one direction or the other.
const STEP: f64 = 1.0;
/// The periods of 20 kHz and of 20 Hz.
const SHORTEST: u64 = 50_000_000;
const LONGEST: u64 = 50_000_000_000;
/// Without a rising edge for this long it is silent.
const SILENCE: Delay = Delay::new(Span::from_ms(100));

/// As a mean between two view closings, whatever its direction.
const AMPS: Limit = Limit {
    attribute: "max_amps",
    default: 0.03,
    unit: "A",
    source: "estimated: piezo discs are usually rated 30 V, which is 30 mA through the 1 kilohm",
};

pub(super) const CARD: ModelCard = ModelCard {
    equations: "i = v / R; sounds while its last two periods lie between 50 us and 50 ms and differ by 5 % \
        of the longer one at most; f = 2 / (their sum)",
    units: "V, A, ohm, s, Hz",
    assumptions: "a passive piezo disc; an edge is a rise of the voltage of `2` above `1` by 1 V, seen when \
        one of the two pins passes 0.8 V or 2.0 V above 0 V; silent 100 ms after the last edge",
    valid_range: "20 Hz to 20 kHz, between signals that pass 0.8 V and 2.0 V",
    not_modelled: "the capacitance of the disc (it comes with the full analog circuit, and with it the \
        current at every edge), buzzers with an oscillator of their own (a steady voltage is silent here), \
        loudness, resonance, the shape of the sound, damage: too much current is told and nothing breaks",
    parameters: &[
        ("resistance", "1000 ohm", "estimated"),
        ("edge", "1 V", "estimated"),
    ],
    limits: &[AMPS],
    validation: Validation::Analytic,
};

pub(super) const PART: Part = Part {
    kind: "buzzer",
    build,
    card: Some(&CARD),
    pins: Pins::Named(&["1", "2"]),
    properties: &[Property::new(
        "volume",
        What::Number {
            default: 1.0,
            least: 0.0,
            most: 1.0,
            unit: "",
        },
    )
    .idle()],
    views: &[
        View {
            name: "hertz",
            unit: Some("Hz"),
        },
        View {
            name: "sounds",
            unit: None,
        },
    ],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    // Only how loud it is played.
    part.number("volume")?;
    let most = part.limit(&AMPS)?;
    let sense = Some(Sense {
        fall: 0.8,
        rise: 2.0,
        of: Of::Volts,
    });
    let mut pins = part.pins();
    for pin in &mut pins {
        pin.sense = sense;
    }
    let disc = ElementSpec {
        most_amps: Some(most),
        ..ElementSpec::new(Conductor::Resistor(OHMS), 1, 0)
    };
    let buzzer = PartSpec::behaviour(part.id(), pins, Box::new(Buzzer::default()));
    part.add(buzzer.elements(vec![disc]));
    Ok(())
}

#[derive(Clone, Default)]
struct Buzzer {
    /// The highest or lowest voltage since it turned, and which way it goes.
    extreme: f64,
    rising: bool,
    /// When it last rose.
    last: Option<SimTime>,
    /// The last two periods in picoseconds, the newest first; 0: there was none.
    periods: [u64; 2],
}

impl Buzzer {
    /// Whether the voltage has begun to rise now.
    fn rose(&mut self, volts: f64) -> bool {
        let turned = if self.rising {
            self.extreme = self.extreme.max(volts);
            volts <= self.extreme - STEP
        } else {
            self.extreme = self.extreme.min(volts);
            volts >= self.extreme + STEP
        };
        if turned {
            self.rising = !self.rising;
            self.extreme = volts;
        }
        turned && self.rising
    }

    /// The frequency while it sounds.
    fn hertz(&self) -> Option<f64> {
        let [a, b] = self.periods;
        let heard = |p| (SHORTEST..=LONGEST).contains(&p);
        let equal = a.abs_diff(b) <= a.max(b) / 20;
        (heard(a) && heard(b) && equal).then(|| 2e12 / (a + b) as f64)
    }
}

impl Behaviour for Buzzer {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        let volts = ctx.volts(1) - ctx.volts(0);
        if why.started() {
            self.extreme = volts;
            return;
        }
        if why.timer(0) {
            self.last = None;
            self.periods = [0; 2];
        }
        if (why.pin(0) || why.pin(1)) && self.rose(volts) {
            if let Some(last) = self.last {
                self.periods = [ctx.now().since(last).ps(), self.periods[0]];
            }
            self.last = Some(ctx.now());
            ctx.wake(0, SILENCE);
        }
    }

    fn view(&self, out: &mut ViewWriter<'_>) {
        let hertz = self.hertz();
        out.number(0, hertz.unwrap_or(0.0));
        out.level(1, Level::from(hertz.is_some()));
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}
