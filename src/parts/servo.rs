// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `servo`: pins `PWM`, `V+` and `GND`, attributes `horn` and `horn_color`, which change nothing here. Element 0
//! is its supply load, a resistor from `V+` to `GND` that is smaller while it turns.
//!
//! A pulse on `PWM` sets the target: 0.544 ms is 0 degrees and 2.4 ms is 180, as the Servo library of Arduino
//! sends them. The horn turns to it at a fixed speed; where it is follows from where it started, the target
//! and the time.
//!
//! Views: 0 is the angle now and 1 the target, both in degrees; 2 is high while `V+` is at least 4 V above `GND`.
//! While it turns, the angle is that of at most 10 ms ago.

use super::{ModelCard, Part, Pins, Property, Validation, View, What};
use crate::kernel::{
    Behaviour, Causes, Conductor, Ctx, Delay, ElementSpec, Level, Of, PartSpec, Sense, ViewWriter,
};
use crate::{Builder, LoadError};
use eon_prova_time::{SimTime, Span};

const PWM: u8 = 0;
const SUPPLY: u8 = 1;
const GROUND: u8 = 2;

/// The load from `V+` to `GND`: 10 mA standing and 150 mA turning at 5 V.
const STANDING_OHMS: f64 = 500.0;
const TURNING_OHMS: f64 = 5.0 / 0.15;
/// Below it the horn stands.
const LEAST_VOLTS: f64 = 4.0;
/// 60 degrees in 0.1 s.
const DEGREES_PER_PS: f64 = 600e-12;
/// The pulses of 0 and 180 degrees, and the shortest and longest that are taken, in picoseconds.
const AT_0: f64 = 544e6;
const AT_180: f64 = 2_400e6;
const PULSES: std::ops::RangeInclusive<u64> = 400_000_000..=2_600_000_000;
/// From one pulse to the next.
const LONGEST_PERIOD: u64 = 100_000_000_000;
/// How often the angle is looked at while it turns, for the view.
const LOOK_PS: u64 = 10_000_000_000;

pub(super) const CARD: ModelCard = ModelCard {
    equations: "target = (width - 0.544 ms) / (2.4 ms - 0.544 ms) * 180 degrees, kept within 0 and 180; \
        the angle goes to it at 600 degrees per second; supply: i = v / R, R = 500 ohm standing and \
        33.3 ohm turning",
    units: "V, A, ohm, s, degrees",
    assumptions: "pulses of 0.4 to 2.6 ms that begin at most 100 ms after the one before; so the first \
        pulse of a row moves nothing; the signal reads high from 2.0 V and low to 0.8 V above 0 V; it turns \
        only while V+ is at least 4 V above GND, and forgets its target without it; 0 degrees at the start",
    valid_range: "4 V to 6 V; 0 to 180 degrees",
    not_modelled: "torque, load and stall, the current of starting, acceleration, dead band, jitter, \
        overshoot, the speed at other voltages, too much voltage (nothing warns of it), damage",
    parameters: &[
        ("pulse at 0 degrees", "0.544 ms", "Arduino Servo library"),
        ("pulse at 180 degrees", "2.4 ms", "Arduino Servo library"),
        (
            "speed",
            "0.1 s per 60 degrees",
            "estimated: the usual figure for an SG90 at 4.8 V",
        ),
        ("least supply voltage", "4 V", "estimated"),
        ("current standing at 5 V", "10 mA", "estimated"),
        ("current turning at 5 V", "150 mA", "estimated"),
    ],
    limits: &[],
    validation: Validation::Analytic,
};

pub(super) const PART: Part = Part {
    kind: "servo",
    build,
    card: Some(&CARD),
    pins: Pins::Named(&["PWM", "V+", "GND"]),
    properties: &[
        Property::new("horn", What::Text("")).idle(),
        Property::new("horn_color", What::Text("")).idle(),
    ],
    views: &[
        View {
            name: "angle",
            unit: Some("deg"),
        },
        View {
            name: "target",
            unit: Some("deg"),
        },
        View {
            name: "powered",
            unit: None,
        },
    ],
};

pub(crate) fn build(part: &mut Builder<'_>) -> Result<(), LoadError> {
    // Only change how it is drawn.
    part.word("horn")?;
    part.word("horn_color")?;
    // The supply pins are not rails: they may come through a switch or from a pin. Their levels only wake
    // the servo when its supply may have changed.
    let edges = [(0.8, 2.0), (LEAST_VOLTS - 1e-3, LEAST_VOLTS), (0.8, 2.0)];
    let mut pins = part.pins();
    for (pin, (fall, rise)) in pins.iter_mut().zip(edges) {
        pin.sense = Some(Sense {
            fall,
            rise,
            of: Of::Volts,
        });
    }
    let load = ElementSpec::new(
        Conductor::Resistor(STANDING_OHMS),
        SUPPLY.into(),
        GROUND.into(),
    );
    let servo = PartSpec::behaviour(part.id(), pins, Box::new(Servo::default()));
    part.add(servo.elements(vec![load]));
    Ok(())
}

#[derive(Clone, Default)]
struct Servo {
    powered: bool,
    /// Where it was at `since`, and where it goes, in degrees.
    from: f64,
    target: f64,
    since: SimTime,
    /// Where it was when it last reacted.
    angle: f64,
    turning: bool,
    /// The level of the signal, when it last rose, and when the pulse began that is to be taken.
    high: bool,
    rose: Option<SimTime>,
    pulse: Option<SimTime>,
}

impl Servo {
    fn angle_at(&self, now: SimTime) -> f64 {
        let way = now.since(self.since).ps() as f64 * DEGREES_PER_PS;
        let far = self.target - self.from;
        if way >= far.abs() {
            self.target
        } else {
            self.from + way.copysign(far)
        }
    }

    fn go(&mut self, now: SimTime, target: f64) {
        self.from = self.angle;
        self.target = target;
        self.since = now;
    }

    /// The signal has changed.
    fn signal(&mut self, now: SimTime, high: bool) {
        if high == self.high {
            return;
        }
        self.high = high;
        if high {
            let soon = |last| now.since(last).ps() <= LONGEST_PERIOD;
            self.pulse = self.rose.is_some_and(soon).then_some(now);
            self.rose = Some(now);
        } else if let Some(began) = self.pulse.take() {
            let width = now.since(began).ps();
            if self.powered && PULSES.contains(&width) {
                let degrees = (width as f64 - AT_0) / (AT_180 - AT_0) * 180.0;
                let degrees = degrees.clamp(0.0, 180.0);
                if degrees.to_bits() != self.target.to_bits() {
                    self.go(now, degrees);
                }
            }
        }
    }
}

impl Behaviour for Servo {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        let now = ctx.now();
        self.angle = self.angle_at(now);
        self.powered = ctx.volts(SUPPLY) - ctx.volts(GROUND) >= LEAST_VOLTS;
        if !self.powered {
            self.go(now, self.angle);
        }
        if why.started() {
            self.high = ctx.level(PWM).is_high();
        } else if why.pin(PWM) {
            self.signal(now, ctx.level(PWM).is_high());
        }
        let far = (self.target - self.angle).abs();
        let turning = far > 0.0;
        if turning != self.turning {
            self.turning = turning;
            let ohms = if turning { TURNING_OHMS } else { STANDING_OHMS };
            ctx.set_element(0, ohms, Delay::MIN);
        }
        if turning {
            // Rounded up, so that the last look finds it there.
            let there = (far / DEGREES_PER_PS) as u64 + 1;
            ctx.wake(0, Delay::new(Span::from_ps(there.min(LOOK_PS))));
        } else {
            ctx.cancel(0);
        }
    }

    fn view(&self, out: &mut ViewWriter<'_>) {
        out.number(0, self.angle);
        out.number(1, self.target);
        out.level(2, Level::from(self.powered));
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}
