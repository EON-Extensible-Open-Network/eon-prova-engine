// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What flows, added up in simulated time at each change (docs/architecture.md, section 5.6). Between two
//! changes everything is constant, so a sum is exact and nothing is sampled. A value that lasts no time is
//! never seen here.

use crate::{NetIx, PartIx};
use eon_prova_analog::Held;
use eon_prova_time::{SimTime, Span};

/// The parts of a window. More would make the curve finer and the memory larger.
const SLICES: u64 = 100;
/// The rhythm is told from at most this many periods.
const PERIODS: usize = 16;
/// Changes of the current that are smaller than both are none: this share of it, and this many amperes.
const FLAT: f64 = 1e-3;
const LEAST_AMPS: f64 = 1e-9;
/// Periods are equal if they are this close to the one in the middle: one part in so many.
const EQUAL: u64 = 50;

/// What a meter looks at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeterSpec {
    /// This element of a part: from its `a` to its `b`.
    Element(PartIx, u16),
    /// What these pins give together to their net, or `into`: what the net gives to them. Pins of metal and
    /// pins that hold the net ([`crate::Kernel::holds`]) add nothing: what a supply gives is what its net
    /// gives into all the others.
    Pins {
        net: NetIx,
        pins: Vec<(PartIx, u16)>,
        into: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterError {
    /// The window is shorter than [`crate::Kernel::LEAST_WINDOW`] or longer than
    /// [`crate::Kernel::MOST_WINDOW`].
    Window,
    /// More than [`crate::Limits::meters`].
    TooMany { limit: usize },
    /// Number of the [`MeterSpec`] that names something that is not there.
    Unknown(usize),
}

/// A meter as it stands at `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeterReading {
    pub at: SimTime,
    /// Of an element between its two ends, of pins above the common reference.
    pub volts: f64,
    /// How much `volts` can be trusted; of an element that of its weaker end. With [`Held::Not`] it is a
    /// number of the solver and no measurement. Current and power are right all the same.
    pub held: Held,
    pub amps: f64,
    /// Since the meters were started.
    pub total: Figures,
    /// The whole slices of the window that are over. None at the beginning: then it has no length.
    pub window: Figures,
    pub rhythm: Rhythm,
}

/// Sums over a time, and the ends of what was there in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figures {
    pub from: SimTime,
    pub to: SimTime,
    /// With the sign of the current.
    pub coulombs: f64,
    /// Joules that came out of it, and that went into it. Neither is negative, and what gives at one time
    /// and takes at another has both.
    pub gives: f64,
    pub takes: f64,
    /// Amperes.
    pub lowest: f64,
    pub highest: f64,
    pub lowest_volts: f64,
    pub highest_volts: f64,
}

impl Figures {
    pub fn seconds(&self) -> f64 {
        self.to.since(self.from).ps() as f64 / 1e12
    }

    /// The mean current. `None`, here and below: no time has passed.
    pub fn amps(&self) -> Option<f64> {
        self.mean(self.coulombs)
    }

    /// The mean power that it gives.
    pub fn watts_given(&self) -> Option<f64> {
        self.mean(self.gives)
    }

    /// The mean power that it takes.
    pub fn watts_taken(&self) -> Option<f64> {
        self.mean(self.takes)
    }

    fn mean(&self, sum: f64) -> Option<f64> {
        (self.from < self.to).then(|| sum / self.seconds())
    }
}

/// How the current comes and goes. It is on while it is on that side of the middle between its lowest and
/// its highest value of the window that is further from 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rhythm {
    /// It has not changed in the window by more than a thousandth, or a nanoampere.
    Steady,
    Periodic(Periods),
    /// It changes, and there are no equal periods, or fewer than two yet.
    Irregular,
}

/// Means over whole periods, each from one time it goes on to the next: those that have begun in the window,
/// but at least the last 2 and at most the last 16. At least seven of eight are within 2 % of the one in the
/// middle, and only these are counted here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Periods {
    pub period: Span,
    /// How long it is on in a period.
    pub on: Span,
    pub amps: f64,
    pub watts_given: f64,
    pub watts_taken: f64,
    /// How many are counted, of how many that were looked at.
    pub periods: u8,
    pub of: u8,
}

impl Periods {
    pub fn hertz(&self) -> f64 {
        1e12 / self.period.ps() as f64
    }

    /// The part of the time that it is on, from 0 to 1.
    pub fn share(&self) -> f64 {
        self.on.ps() as f64 / self.period.ps() as f64
    }
}

/// A piece of the curve of a current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub from: SimTime,
    pub to: SimTime,
    pub lowest: f64,
    pub highest: f64,
    /// The mean.
    pub amps: f64,
}

/// What stays the same between two changes.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stay {
    pub volts: f64,
    pub amps: f64,
    /// Watts. Negative: it takes them.
    pub gives: f64,
}

/// Amperes and watts times picoseconds.
#[derive(Clone, Copy, Debug)]
struct Sum {
    charge: f64,
    gives: f64,
    takes: f64,
    lowest: f64,
    highest: f64,
    lowest_volts: f64,
    highest_volts: f64,
}

impl Sum {
    const NOTHING: Sum = Sum {
        charge: 0.0,
        gives: 0.0,
        takes: 0.0,
        lowest: f64::INFINITY,
        highest: f64::NEG_INFINITY,
        lowest_volts: f64::INFINITY,
        highest_volts: f64::NEG_INFINITY,
    };

    fn add(&mut self, stay: &Stay, ps: u64) {
        if ps == 0 {
            return;
        }
        let length = ps as f64;
        self.charge += stay.amps * length;
        self.gives += stay.gives.max(0.0) * length;
        self.takes += (-stay.gives).max(0.0) * length;
        self.lowest = self.lowest.min(stay.amps);
        self.highest = self.highest.max(stay.amps);
        self.lowest_volts = self.lowest_volts.min(stay.volts);
        self.highest_volts = self.highest_volts.max(stay.volts);
    }

    fn join(&mut self, other: &Sum) {
        self.charge += other.charge;
        self.gives += other.gives;
        self.takes += other.takes;
        self.lowest = self.lowest.min(other.lowest);
        self.highest = self.highest.max(other.highest);
        self.lowest_volts = self.lowest_volts.min(other.lowest_volts);
        self.highest_volts = self.highest_volts.max(other.highest_volts);
    }

    /// `now`: what it is if no time has passed.
    fn figures(&self, from: SimTime, to: SimTime, now: &Stay) -> Figures {
        let sum = if from < to { *self } else { Sum::NOTHING };
        let or = |value: f64, now: f64| if value.is_finite() { value } else { now };
        Figures {
            from,
            to,
            coulombs: sum.charge / 1e12,
            gives: sum.gives / 1e12,
            takes: sum.takes / 1e12,
            lowest: or(sum.lowest, now.amps),
            highest: or(sum.highest, now.amps),
            lowest_volts: or(sum.lowest_volts, now.volts),
            highest_volts: or(sum.highest_volts, now.volts),
        }
    }
}

/// The sums of one meter. All of it follows from the changes alone: reading works on a copy, so when and how
/// often somebody reads means nothing.
#[derive(Clone, Debug)]
pub(crate) struct Running {
    /// Slice `n` begins `n` times `width` after `mark`.
    mark: SimTime,
    width: u64,
    stay: Stay,
    /// Everything before it is in the sums.
    since: SimTime,
    /// The slice that is not over.
    open: Sum,
    number: u64,
    /// All slices that are over together, and the last ones: slice `n` is at `n % SLICES`.
    total: Sum,
    slices: Vec<Sum>,
    beat: Beat,
}

impl Running {
    /// `window` is divided into [`SLICES`].
    pub fn new(mark: SimTime, window: Span, stay: Stay) -> Running {
        Running {
            mark,
            width: (window.ps() / SLICES).max(1),
            stay,
            since: mark,
            open: Sum::NOTHING,
            number: 0,
            total: Sum::NOTHING,
            slices: Vec::new(),
            beat: Beat::new(stay.amps),
        }
    }

    pub fn since(&self) -> SimTime {
        self.since
    }

    /// From `at` on it is `stay`. Of several changes at one instant only the last one counts, and one before
    /// the meter was started only says what it begins with.
    pub fn change(&mut self, at: SimTime, stay: Stay) {
        self.pass(at);
        self.stay = stay;
    }

    /// Adds up everything before `to`.
    fn pass(&mut self, to: SimTime) {
        if to <= self.since {
            return;
        }
        let Running { stay, since, .. } = *self;
        self.beat.begin(since, stay.amps);
        self.beat.add(&stay, to.since(since).ps());
        let (mut from, first) = (since, self.number);
        while to >= self.start(self.number + 1) {
            let end = self.start(self.number + 1);
            self.open.add(&stay, end.since(from).ps());
            self.total.join(&self.open);
            let place = (self.number % SLICES) as usize;
            if place < self.slices.len() {
                self.slices[place] = self.open;
            } else {
                self.slices.push(self.open);
            }
            (self.open, from) = (Sum::NOTHING, end);
            self.number += 1;
            // Of a long stay only the last slices are kept.
            let skip = (to.since(end).ps() / self.width).saturating_sub(SLICES);
            if skip > 0 {
                self.total.add(&stay, skip * self.width);
                self.slices.resize(SLICES as usize, Sum::NOTHING);
                self.number += skip;
                from = self.start(self.number);
            }
        }
        self.open.add(&stay, to.since(from).ps());
        self.since = to;
        if self.number > first {
            let window = self.window();
            if !flat(window.lowest, window.highest) {
                self.beat.range(window.lowest, window.highest);
            }
        }
    }

    fn start(&self, slice: u64) -> SimTime {
        let after = Span::from_ps(self.width.saturating_mul(slice));
        self.mark.after(after)
    }

    /// The numbers of the slices that are over and kept.
    fn kept(&self) -> std::ops::Range<u64> {
        self.number.saturating_sub(SLICES)..self.number
    }

    fn window(&self) -> Sum {
        let mut sum = Sum::NOTHING;
        for slice in self.kept() {
            sum.join(&self.slices[(slice % SLICES) as usize]);
        }
        sum
    }

    /// As it stands at `at`, which must not be before the last change.
    fn at(&self, at: SimTime) -> Running {
        let mut now = self.clone();
        now.pass(at);
        now
    }

    pub fn read(&self, at: SimTime, held: Held) -> MeterReading {
        let now = self.at(at);
        let at = now.since;
        let (window, kept) = (now.window(), now.kept());
        let (from, to) = (now.start(kept.start), now.start(kept.end));
        let mut total = now.total;
        total.join(&now.open);
        // The open slice as well, or a rhythm would be told too late.
        let mut late = window;
        late.join(&now.open);
        let rhythm = if at == now.mark {
            Rhythm::Steady
        } else {
            let flat = flat(late.lowest, late.highest);
            let window = Span::from_ps(self.width.saturating_mul(SLICES));
            now.beat.rhythm(at, window, flat)
        };
        MeterReading {
            at,
            volts: now.stay.volts,
            held,
            amps: now.stay.amps,
            total: total.figures(now.mark, at, &now.stay),
            window: window.figures(from, to, &now.stay),
            rhythm,
        }
    }

    /// The slices of the window, and at last the one that is not over.
    pub fn curve(&self, at: SimTime, out: &mut Vec<Slice>) {
        let now = self.at(at);
        let slice = |sum: &Sum, from: SimTime, to: SimTime| Slice {
            from,
            to,
            lowest: sum.lowest,
            highest: sum.highest,
            amps: sum.charge / to.since(from).ps() as f64,
        };
        out.extend(now.kept().map(|n| {
            let sum = &now.slices[(n % SLICES) as usize];
            slice(sum, now.start(n), now.start(n + 1))
        }));
        let from = now.start(now.number);
        if from < now.since {
            out.push(slice(&now.open, from, now.since));
        }
    }
}

fn flat(lowest: f64, highest: f64) -> bool {
    highest - lowest <= f64::max(LEAST_AMPS, FLAT * lowest.abs().max(highest.abs()))
}

/// From one time the current goes on to the next.
#[derive(Clone, Copy, Debug, Default)]
struct Period {
    ps: u64,
    on: u64,
    charge: f64,
    gives: f64,
    takes: f64,
}

/// Finds the periods of a current.
#[derive(Clone, Debug)]
struct Beat {
    lowest: f64,
    highest: f64,
    /// The current of the last stay, and whether that was on.
    last: f64,
    on: bool,
    /// When it went on the last time, and what has come since.
    rise: Option<SimTime>,
    open: Period,
    /// Period `n` is at `n % PERIODS`.
    periods: [Period; PERIODS],
    count: u64,
}

impl Beat {
    fn new(amps: f64) -> Beat {
        Beat {
            lowest: amps,
            highest: amps,
            last: amps,
            on: false,
            rise: None,
            open: Period::default(),
            periods: [Period::default(); PERIODS],
            count: 0,
        }
    }

    fn is_on(&self, amps: f64) -> bool {
        let middle = f64::midpoint(self.lowest, self.highest);
        if self.highest.abs() >= self.lowest.abs() {
            amps > middle
        } else {
            amps < middle
        }
    }

    fn begin(&mut self, at: SimTime, amps: f64) {
        if amps.to_bits() == self.last.to_bits() {
            return;
        }
        if amps < self.lowest || amps > self.highest {
            self.range(self.lowest.min(amps), self.highest.max(amps));
        }
        let on = self.is_on(amps);
        if on && !self.on {
            if self.rise.is_some() {
                self.periods[(self.count % PERIODS as u64) as usize] = self.open;
                self.count += 1;
            }
            self.rise = Some(at);
            self.open = Period::default();
        }
        (self.on, self.last) = (on, amps);
    }

    fn add(&mut self, stay: &Stay, ps: u64) {
        let length = ps as f64;
        self.open.ps += ps;
        self.open.on += if self.on { ps } else { 0 };
        self.open.charge += stay.amps * length;
        self.open.gives += stay.gives.max(0.0) * length;
        self.open.takes += (-stay.gives).max(0.0) * length;
    }

    /// Between other ends other values are on. If that is so for one of the ends themselves, the old or the
    /// new ones, the periods until now were those of something else.
    fn range(&mut self, lowest: f64, highest: f64) {
        let ends = [self.lowest, self.highest, lowest, highest];
        let before = ends.map(|amps| self.is_on(amps));
        (self.lowest, self.highest) = (lowest, highest);
        if ends.map(|amps| self.is_on(amps)) != before {
            (self.rise, self.count) = (None, 0);
            self.on = self.is_on(self.last);
        }
    }

    /// `still`: it is flat in the window.
    fn rhythm(&self, at: SimTime, window: Span, still: bool) -> Rhythm {
        // A period longer than the window makes it flat for a while, but not steady.
        let periodic = (!flat(self.lowest, self.highest)).then(|| self.periodic(at, window));
        match periodic.flatten() {
            Some(periods) => Rhythm::Periodic(periods),
            None if still => Rhythm::Steady,
            None => Rhythm::Irregular,
        }
    }

    fn periodic(&self, at: SimTime, window: Span) -> Option<Periods> {
        let rise = self.rise?;
        let known = self.count.min(PERIODS as u64);
        let mut lengths = [0; PERIODS];
        let (mut of, mut age) = (0, at.since(rise).ps());
        for back in 1..=known {
            let period = &self.periods[((self.count - back) % PERIODS as u64) as usize];
            age = age.saturating_add(period.ps);
            if of >= 2 && age > window.ps() {
                break;
            }
            lengths[of] = period.ps;
            of += 1;
        }
        if of < 2 {
            return None;
        }
        lengths[..of].sort_unstable();
        let middle = lengths[of / 2];
        let equal = |p: &Period| p.ps.abs_diff(middle) <= middle / EQUAL;
        let looked_at = (1..=of as u64).map(|back| (self.count - back) % PERIODS as u64);
        let looked_at = looked_at.map(|place| &self.periods[place as usize]);
        let (mut sum, mut equals) = (Period::default(), 0);
        for period in looked_at.filter(|p| equal(p)) {
            sum.ps += period.ps;
            sum.on += period.on;
            sum.charge += period.charge;
            sum.gives += period.gives;
            sum.takes += period.takes;
            equals += 1;
        }
        // The next one is long overdue: it has stopped.
        let stopped = at.since(rise).ps() / 2 > middle;
        if equals * 8 < of * 7 || stopped {
            return None;
        }
        let ps = sum.ps as f64;
        Some(Periods {
            period: Span::from_ps(sum.ps / equals as u64),
            on: Span::from_ps(sum.on / equals as u64),
            amps: sum.charge / ps,
            watts_given: sum.gives / ps,
            watts_taken: sum.takes / ps,
            periods: equals as u8,
            of: of as u8,
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::panic,
    reason = "ends of a range are values that were there, to the bit"
)]
mod tests {
    use super::*;

    const WINDOW: Span = Span::from_ms(100);

    fn us(us: u64) -> SimTime {
        SimTime::ZERO.after(Span::from_us(us))
    }

    /// A resistor of 500 ohms that takes this many milliamperes.
    fn takes(milliamperes: f64) -> Stay {
        let amps = milliamperes / 1e3;
        let volts = 500.0 * amps;
        let gives = -volts * amps;
        Stay { volts, amps, gives }
    }

    /// Milliamperes from these microseconds on.
    fn meter(changes: impl IntoIterator<Item = (u64, f64)>) -> Running {
        let mut meter = Running::new(SimTime::ZERO, WINDOW, takes(0.0));
        for (at, milliamperes) in changes {
            meter.change(us(at), takes(milliamperes));
        }
        meter
    }

    fn read(meter: &Running, at: u64) -> MeterReading {
        meter.read(us(at), Held::Firmly)
    }

    fn near(found: f64, right: f64) {
        assert!(
            (found - right).abs() <= 1e-12 * right.abs(),
            "{found}, not {right}"
        );
    }

    /// On and off, so that it goes on every `period` microseconds and stays on for `on`.
    fn pulses(period: u64, on: u64, times: u64) -> impl Iterator<Item = (u64, f64)> + Clone {
        (0..times).flat_map(move |n| [(n * period, 10.0), (n * period + on, 0.0)])
    }

    fn periods(rhythm: Rhythm) -> Periods {
        match rhythm {
            Rhythm::Periodic(periods) => periods,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn half_of_the_time_is_half_of_the_current() {
        let meter = meter(pulses(10_000, 5_000, 3).filter(|c| c.0 <= 23_500));
        let now = read(&meter, 23_500);
        assert_eq!((now.at, now.amps, now.volts), (us(23_500), 0.01, 5.0));
        // On from 0 to 5, 10 to 15 and 20 to 23.5 ms: 13.5 ms of 10 mA at 5 V, which are 135 uC and 675 uJ.
        let total = now.total;
        assert_eq!((total.from, total.to), (us(0), us(23_500)));
        near(total.coulombs, 135e-6);
        near(total.takes, 675e-6);
        assert_eq!(total.gives, 0.0);
        assert_eq!([total.lowest, total.highest], [0.0, 0.01]);
        assert_eq!([total.lowest_volts, total.highest_volts], [0.0, 5.0]);
        // A slice is 1 ms, and 23 are over: 13 ms of it.
        let window = now.window;
        assert_eq!((window.from, window.to), (us(0), us(23_000)));
        near(window.coulombs, 130e-6);
        near(window.amps().unwrap(), 130e-6 / 23e-3);
        // Of 50 mW while it is on.
        near(window.watts_taken().unwrap(), 50e-3 * 13.0 / 23.0);
        // Whole periods only: two.
        let rhythm = periods(now.rhythm);
        assert_eq!(
            (rhythm.period, rhythm.on),
            (Span::from_ms(10), Span::from_ms(5))
        );
        assert_eq!((rhythm.periods, rhythm.of), (2, 2));
        near(rhythm.hertz(), 100.0);
        near(rhythm.share(), 0.5);
        near(rhythm.amps, 5e-3);
        near(rhythm.watts_taken, 25e-3);
        assert_eq!(rhythm.watts_given, 0.0);
    }

    #[test]
    fn the_window_forgets_what_is_older() {
        // 2 mA, from 50 ms on 4 mA, from 160 ms on 6 mA.
        let meter = meter([(0, 2.0), (50_000, 4.0), (160_000, 6.0)]);
        let now = read(&meter, 180_000);
        // From 80 to 180 ms: 80 ms of 4 mA and 20 ms of 6 mA.
        assert_eq!((now.window.from, now.window.to), (us(80_000), us(180_000)));
        near(now.window.coulombs, 80e-3 * 4e-3 + 20e-3 * 6e-3);
        assert_eq!([now.window.lowest, now.window.highest], [4e-3, 6e-3]);
        near(
            now.total.coulombs,
            50e-3 * 2e-3 + 110e-3 * 4e-3 + 20e-3 * 6e-3,
        );
        assert_eq!([now.total.lowest, now.total.highest], [2e-3, 6e-3]);
        let mut curve = Vec::new();
        meter.curve(us(180_500), &mut curve);
        // A hundred slices from 80 ms on, and half of one.
        assert_eq!(curve.len(), 101);
        let last_of_4 = curve[79];
        assert_eq!((last_of_4.from, last_of_4.to), (us(159_000), us(160_000)));
        assert_eq!([last_of_4.lowest, last_of_4.highest], [4e-3, 4e-3]);
        assert_eq!((curve[80].from, curve[80].highest), (us(160_000), 6e-3));
        assert_eq!((curve[100].from, curve[100].to), (us(180_000), us(180_500)));
        near(curve[100].amps, 6e-3);
        assert!(curve.windows(2).all(|pair| pair[0].to == pair[1].from));
    }

    #[test]
    fn an_hour_without_a_change_is_read_at_once() {
        let hour = 3_600_000_000;
        let meter = meter([(0, 1.0), (1_000, 2.0)]);
        let now = read(&meter, hour + 500);
        near(now.total.coulombs, 1e-6 + 2e-3 * (3_600.0 - 0.5e-3));
        assert_eq!(
            (now.window.from, now.window.to),
            (us(hour - 100_000), us(hour))
        );
        near(now.window.coulombs, 2e-4);
        assert_eq!(now.rhythm, Rhythm::Steady);
        // And it goes on from there in the same way.
        let mut meter = meter;
        meter.change(us(hour), takes(3.0));
        near(read(&meter, hour + 50_000).window.coulombs, 1e-4 + 1.5e-4);
    }

    #[test]
    fn what_takes_no_time_is_not_there() {
        // 99 mA at the start, at a change and at the end of a slice, each for no time.
        let mut changes = vec![(0, 99.0)];
        changes.extend((0..50).flat_map(|n| [(n * 1_000, 99.0), (n * 1_000, 1.0)]));
        let now = read(&meter(changes), 50_000);
        assert_eq!([now.total.lowest, now.total.highest], [1e-3, 1e-3]);
        near(now.total.coulombs, 50e-6);
        assert_eq!(now.rhythm, Rhythm::Steady);
    }

    #[test]
    fn nothing_flows() {
        let now = read(&meter([]), 70_300);
        assert_eq!(
            (now.amps, now.total.coulombs, now.total.takes),
            (0.0, 0.0, 0.0)
        );
        assert_eq!([now.window.lowest, now.window.highest], [0.0, 0.0]);
        assert_eq!((now.window.amps(), now.rhythm), (Some(0.0), Rhythm::Steady));
        // No time has passed: there is no mean, and that is not 0.
        let start = read(&meter([(0, 1.0)]), 0);
        assert_eq!(
            (start.amps, start.total.amps(), start.window.amps()),
            (1e-3, None, None)
        );
        assert_eq!(read(&meter([(0, 1.0)]), 999).window.watts_taken(), None);
    }

    #[test]
    fn the_time_on_is_that_of_the_larger_current() {
        // 3 of 10 ms at -10 mA: a pin that takes. And 3 of 10 ms at 10 mA above 2 mA.
        for (on, off) in [(-10.0, 0.0), (10.0, 2.0), (-10.0, 4.0)] {
            let turn = |(at, amps): (u64, f64)| (at, if amps > 0.0 { on } else { off });
            let meter = meter(pulses(10_000, 3_000, 9).map(turn));
            let rhythm = periods(read(&meter, 85_000).rhythm);
            assert_eq!(
                (rhythm.period, rhythm.on),
                (Span::from_ms(10), Span::from_ms(3))
            );
            near(rhythm.amps, (0.3 * on + 0.7 * off) / 1e3);
        }
    }

    #[test]
    fn a_period_longer_than_the_window_is_found() {
        // 400 ms on, 400 ms off; known after two whole ones, also while nothing changes for a window.
        let meter = |to: u64| meter(pulses(800_000, 400_000, 9).filter(move |c| c.0 <= to));
        let rhythm = |at| read(&meter(at), at).rhythm;
        assert_eq!(rhythm(1_250_000), Rhythm::Irregular);
        assert_eq!(rhythm(1_599_999), Rhythm::Steady);
        for at in [1_600_001, 1_750_000, 2_350_000, 2_399_999] {
            let rhythm = periods(rhythm(at));
            assert_eq!((rhythm.period, rhythm.periods), (Span::from_ms(800), 2));
            assert_eq!(rhythm.on, Span::from_ms(400));
        }
    }

    #[test]
    fn a_rhythm_that_stops_or_changes_is_told_anew() {
        // 2 ms periods for 60 ms, then on for ever.
        let mut changes: Vec<_> = pulses(2_000, 500, 30).collect();
        changes.push((60_000, 10.0));
        let stopped = meter(changes.clone());
        assert_eq!(periods(read(&stopped, 60_100).rhythm).periods, 16);
        // Another one is overdue by more than a period, but the window still has some.
        assert_eq!(read(&stopped, 64_100).rhythm, Rhythm::Irregular);
        assert_eq!(read(&stopped, 159_600).rhythm, Rhythm::Irregular);
        assert_eq!(read(&stopped, 161_000).rhythm, Rhythm::Steady);

        // 3 ms periods instead: after 14 of them the others are at most two of sixteen.
        changes.pop();
        changes.extend(pulses(3_000, 1_500, 30).map(|(at, amps)| (at + 60_000, amps)));
        let other = |at: u64| {
            let until = changes.iter().copied().filter(|c| c.0 <= at);
            read(&meter(until), at).rhythm
        };
        assert_eq!(other(60_000 + 8 * 3_000), Rhythm::Irregular);
        let rhythm = periods(other(60_001 + 14 * 3_000));
        assert_eq!(
            (rhythm.period, rhythm.periods, rhythm.of),
            (Span::from_ms(3), 14, 16)
        );
        near(rhythm.share(), 0.5);
    }

    #[test]
    fn one_period_of_sixteen_may_be_longer_and_no_more_than_that_of_eight() {
        // Every `odd`th one is 6 us longer than its 100 us, as with an interrupt in a loop of a program.
        let rhythm = |odd: u64| {
            let mut at = 0;
            let changes: Vec<_> = (1..40)
                .flat_map(|n| {
                    let start = at;
                    at += if n % odd == 0 { 106 } else { 100 };
                    [(start, 10.0), (start + 40, 0.0)]
                })
                .collect();
            let end = changes[changes.len() - 1].0;
            read(&meter(changes), end).rhythm
        };
        for odd in [8, 16] {
            let rhythm = periods(rhythm(odd));
            assert_eq!(
                (rhythm.period, rhythm.on),
                (Span::from_us(100), Span::from_us(40))
            );
            assert_eq!((rhythm.periods, rhythm.of), (16 - 16 / odd as u8, 16));
        }
        assert_eq!(rhythm(4), Rhythm::Irregular);
        assert_eq!(rhythm(2), Rhythm::Irregular);
    }

    #[test]
    fn a_large_current_long_ago_does_not_hide_a_rhythm() {
        // 100 mA for 10 us, and then 5 mA for 3 of every 10 ms.
        let turns = pulses(10_000, 3_000, 40).map(|(at, amps)| (at + 1_000, amps / 2.0));
        let meter = |to: u64| {
            let first = [(0, 100.0), (10, 0.0)].into_iter();
            meter(first.chain(turns.clone()).filter(move |c| c.0 <= to))
        };
        // While it is in the window, 5 mA are nothing beside it.
        assert_eq!(read(&meter(90_000), 90_000).rhythm, Rhythm::Irregular);
        let rhythm = periods(read(&meter(135_000), 135_000).rhythm);
        assert_eq!(
            (rhythm.period, rhythm.on),
            (Span::from_ms(10), Span::from_ms(3))
        );
    }

    #[test]
    fn the_fastest_pin_there_is() {
        // 8 MHz for 10 ms: 62.5 ns on, 62.5 ns off.
        let mut meter = Running::new(SimTime::ZERO, WINDOW, takes(0.0));
        for n in 0..160_000 {
            let on = if n % 2 == 0 { 10.0 } else { 0.0 };
            meter.change(SimTime::from_ps(n * 62_500), takes(on));
        }
        let now = read(&meter, 10_000);
        assert!(
            (now.total.coulombs / 50e-6 - 1.0).abs() < 1e-11,
            "{:?}",
            now.total
        );
        let rhythm = periods(now.rhythm);
        assert_eq!((rhythm.period.ps(), rhythm.on.ps()), (125_000, 62_500));
        near(rhythm.hertz(), 8e6);
    }

    #[test]
    fn reading_changes_nothing() {
        let read_often = |every: usize| {
            let mut one = meter([]);
            for (n, (at, amps)) in pulses(700, 300, 400).enumerate() {
                one.change(us(at), takes(amps));
                if n % every == 0 {
                    let mut curve = Vec::new();
                    one.curve(us(at + 99), &mut curve);
                    one.read(us(at + 100), Held::Firmly);
                }
            }
            read(&one, 300_000)
        };
        // To the last bit.
        assert_eq!(
            format!("{:?}", read_often(1)),
            format!("{:?}", read_often(1_000))
        );
    }
}
