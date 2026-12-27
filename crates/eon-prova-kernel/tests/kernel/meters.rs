// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Meters on random circuits: they say what the kernel says at every moment, and change nothing.

use crate::hostile::{wild_netlist, BREAKS};
use crate::toys::Random;
use eon_prova_kernel::{
    Figures, Kernel, MeterError, MeterReading, MeterSpec, NetIx, Options, PartIx, RunStatus,
    TraceMode, Work,
};
use eon_prova_time::{SimTime, Span};
use std::collections::BTreeMap;

const WINDOW: Span = Kernel::LEAST_WINDOW;
/// What is left where larger currents cancel, for each ampere that flows anywhere.
const ROUNDING: f64 = 1e-12;

/// Up to a second, and mostly far less.
fn span(random: &mut Random) -> Span {
    Span::from_ps(random.next() >> (24 + random.below(40)))
}

/// A chip that breaks the rules may do so in another way when it is cut elsewhere.
const NEVER: [usize; 2] = [usize::MAX; 2];

fn kernel(seed: u64, one_group: bool, breaks: [usize; 2]) -> Option<Kernel> {
    let options = Options {
        trace: TraceMode::Hash,
        one_group,
        ..Options::default()
    };
    let netlist = wild_netlist(&mut Random(seed), true, breaks);
    Kernel::new(netlist, &options).ok()
}

/// All elements, all pins alone, and for each net all its pins together.
fn everything(kernel: &Kernel) -> Vec<MeterSpec> {
    let mut specs = Vec::new();
    let mut nets: BTreeMap<NetIx, Vec<(PartIx, u16)>> = BTreeMap::new();
    for part in (0..9).map(PartIx) {
        let elements = kernel.inside(part).map_or(0, |inside| inside.0);
        specs.extend((0..elements).map(|e| MeterSpec::Element(part, e)));
        for (pin, net) in (0..).map_while(|pin| Some((pin, kernel.net(part, pin)?))) {
            nets.entry(net).or_default().push((part, pin));
            specs.push(MeterSpec::Pins {
                net,
                pins: vec![(part, pin)],
                into: false,
            });
        }
    }
    for (net, pins) in nets {
        let into = true;
        specs.push(MeterSpec::Pins { net, pins, into });
    }
    specs
}

/// The present of each meter is what the kernel says itself.
fn compare(kernel: &Kernel, specs: &[MeterSpec], seed: u64) -> Vec<MeterReading> {
    let volts = |net| kernel.net_volts(net).volts;
    let all: f64 = specs
        .iter()
        .map(|spec| match *spec {
            MeterSpec::Element(part, e) => kernel.element(part, e).unwrap().amps.abs(),
            MeterSpec::Pins { ref pins, .. } => {
                let amps = pins.iter().map(|&(part, pin)| kernel.pin_amps(part, pin));
                amps.map(|amps| amps.unwrap_or(0.0).abs()).sum()
            }
        })
        .sum();
    let same = |a: f64, b: f64, spec: &MeterSpec| {
        let far = (a - b).abs();
        assert!(
            far <= 1e-12 * a.abs().max(b.abs()),
            "seed {seed}, {spec:?}: {a} and {b}"
        );
    };
    let read = |(n, spec): (usize, &MeterSpec)| {
        let reading = kernel.meter(n).unwrap();
        match spec {
            MeterSpec::Element(part, e) => {
                let element = kernel.element(*part, *e).unwrap();
                same(reading.amps, element.amps, spec);
                assert_eq!(reading.at, element.at);
                let [a, b] = kernel.ends(*part, *e).unwrap();
                let [a, b] = [a, b].map(|pin| volts(kernel.net(*part, pin).unwrap()));
                same(reading.volts, a - b, spec);
                // Ampere-seconds are counted in another way there. Sums that cancel keep the error of
                // their largest part.
                let total = reading.total;
                let size = f64::max(total.highest.abs(), total.lowest.abs()) * total.seconds();
                let far = (total.coulombs - element.amp_seconds).abs();
                assert!(far <= 1e-9 * size, "seed {seed}: {far} of {size}");
            }
            MeterSpec::Pins { net, pins, into } => {
                same(reading.volts, volts(*net), spec);
                // A supply gives what the others take, and that would be all of them.
                let own = pins.iter().filter(|&&(p, n)| !kernel.holds(p, n));
                let own: Vec<f64> = own.map(|&(p, n)| kernel.pin_amps(p, n).unwrap()).collect();
                let sign = if *into { -1.0 } else { 1.0 };
                let sum: f64 = own.iter().sum();
                let far = (reading.amps - sign * sum).abs();
                assert!(
                    far <= ROUNDING * all,
                    "seed {seed}, {spec:?}: {far} of {all}"
                );
            }
        }
        reading
    };
    specs.iter().enumerate().map(read).collect()
}

/// Runs to these times, if `most` is enough work for each. `cut`: with small amounts of it, reading the meters
/// whenever it stops.
fn run(kernel: &mut Kernel, seed: u64, most: u64, cut: bool) -> bool {
    let (mut spans, mut cuts) = (Random(seed ^ 0x5555), Random(seed ^ 0x7777));
    let mut to = SimTime::ZERO;
    for _ in 0..12 {
        to = to.after(span(&mut spans));
        loop {
            let work = if cut { 1 + cuts.next() % 300 } else { most };
            match kernel.run_until(to, Work::new(work)) {
                RunStatus::Reached => break,
                RunStatus::Budget(_) if cut => {
                    kernel.meter(0);
                }
                // Too much is going on in it, or it cannot go on.
                _ => return false,
            }
        }
    }
    true
}

/// Equal but for rounding. `amps`: all that ever flows somewhere, at its largest.
fn close(a: &Figures, b: &Figures, amps: f64) -> bool {
    let near = |a: f64, b: f64, size: f64| (a - b).abs() <= ROUNDING * size;
    let seconds = a.seconds();
    let watts = amps * f64::max(a.lowest_volts.abs(), a.highest_volts.abs());
    (a.from, a.to) == (b.from, b.to)
        && near(a.lowest, b.lowest, amps)
        && near(a.highest, b.highest, amps)
        && near(a.coulombs, b.coulombs, amps * seconds)
        && near(a.gives, b.gives, watts * seconds)
        && near(a.takes, b.takes, watts * seconds)
}

#[test]
fn on_random_circuits_they_say_what_the_kernel_says_and_change_nothing() {
    let (mut finished, mut shared) = (0, 0);
    for seed in 0..4_000 {
        let Some(mut plain) = kernel(seed, false, NEVER) else {
            continue;
        };
        let specs = everything(&plain);
        if specs.is_empty() || !run(&mut plain, seed, 100_000, false) {
            continue;
        }
        finished += 1;
        let metered = |one_group, cut| {
            let mut kernel = kernel(seed, one_group, NEVER).unwrap();
            kernel.start_meters(&specs, WINDOW).unwrap();
            // The meters are work as well.
            assert!(run(&mut kernel, seed, u64::MAX, cut), "seed {seed}");
            assert_eq!(kernel.trace_hash(), plain.trace_hash(), "seed {seed}");
            (compare(&kernel, &specs, seed), kernel.groups())
        };
        let (whole, groups) = metered(false, false);
        // Where it is cut and when somebody reads changes no bit.
        let (cut, _) = metered(false, true);
        assert_eq!(format!("{whole:?}"), format!("{cut:?}"), "seed {seed}");
        // What several groups add up to is what one does.
        if groups > 1 {
            shared += 1;
            let (one, _) = metered(true, false);
            let most = |r: &MeterReading| f64::max(r.total.lowest.abs(), r.total.highest.abs());
            let size = whole.iter().map(most).sum();
            for (n, (a, b)) in whole.iter().zip(&one).enumerate() {
                let same = close(&a.total, &b.total, size) && close(&a.window, &b.window, size);
                assert!(same, "seed {seed}, {:?}, {size}: {a:?} and {b:?}", specs[n]);
            }
        }
    }
    assert!(finished > 300 && shared > 100, "{finished} {shared}");
}

#[test]
fn they_are_asked_for_and_ended_at_any_time() {
    let mut tried = 0;
    // Also with chips that break the rules and circuits that cannot go on.
    for seed in 0..600 {
        let breaks = if seed % 2 == 0 { NEVER } else { BREAKS };
        let Some(mut kernel) = kernel(seed, false, breaks) else {
            continue;
        };
        let specs = everything(&kernel);
        if specs.is_empty() {
            continue;
        }
        let mut random = Random(seed ^ 0xaaaa);
        let mut to = SimTime::ZERO;
        for _ in 0..20 {
            to = to.after(span(&mut random));
            // Often in the middle, where some groups are ahead of others.
            let status = kernel.run_until(to, Work::new(random.next() % 200));
            match random.below(4) {
                0 => {
                    kernel.start_meters(&specs, WINDOW).unwrap();
                    // Nothing before that is in it.
                    for n in 0..specs.len() {
                        let total = kernel.meter(n).unwrap().total;
                        assert_eq!(total.from, total.to, "seed {seed}");
                    }
                    tried += 1;
                }
                1 => {
                    kernel.stop_meters();
                    assert_eq!(kernel.meter(0), None);
                }
                _ if status == RunStatus::Reached && kernel.meter(0).is_some() => {
                    // Without the sums from the start.
                    for (n, spec) in specs.iter().enumerate() {
                        if let MeterSpec::Element(part, e) = spec {
                            let amps = kernel.element(*part, *e).unwrap().amps;
                            let same = kernel.meter(n).unwrap().amps - amps;
                            assert!(same.abs() <= 0.0, "seed {seed}: {same}");
                        }
                    }
                }
                _ => {}
            }
        }
    }
    assert!(tried > 200, "{tried}");
}

#[test]
fn a_wrong_question_is_refused() {
    let mut kernel = (0..).find_map(|seed| kernel(seed, false, NEVER)).unwrap();
    let specs = everything(&kernel);
    let element = MeterSpec::Element(PartIx(77), 0);
    let mut start = |specs: &[MeterSpec], window| kernel.start_meters(specs, window);
    assert_eq!(
        start(std::slice::from_ref(&element), WINDOW),
        Err(MeterError::Unknown(0))
    );
    let elsewhere = MeterSpec::Pins {
        net: NetIx(60_000),
        pins: vec![(PartIx(0), 0)],
        into: false,
    };
    assert_eq!(start(&[elsewhere], WINDOW), Err(MeterError::Unknown(0)));
    for window in [
        Span::ZERO,
        Span::from_ms(99),
        Span::from_secs(1_001),
        Span::MAX,
    ] {
        assert_eq!(start(&specs, window), Err(MeterError::Window));
    }
    let limit = 4_096;
    let many = vec![element; limit + 1];
    assert_eq!(start(&many, WINDOW), Err(MeterError::TooMany { limit }));
}
