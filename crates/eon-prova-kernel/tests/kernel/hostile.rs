// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Random circuits, right ones and wrong ones.

use crate::naive::{simulate, Circuit};
use crate::toys::{self, Random};
use eon_prova_kernel::{
    BaudLink, Behaviour, Causes, Conductor, ControlValue, Core, CoreFault, CoreOutput, Ctx, Delay,
    Diagnostic, Drive, ElementSpec, FrameMark, Heat, Junction, Kernel, Level, Limits, LoadError,
    NetIx, Netlist, Of, Options, PartIx, PartSpec, PinIx, PinRef, PinRole, PinSpec, RunStatus,
    Sense, Severity, Source, Stop, TraceMode, ViewWriter, Work,
};
use eon_prova_time::{SimTime, Span};
use std::collections::BTreeMap;

fn keep() -> Options {
    Options {
        trace: TraceMode::Keep,
        ..Options::default()
    }
}

fn same_as_naive(seeds: std::ops::Range<u64>) {
    let end = SimTime::ZERO.after(Span::from_us(2));
    let mut refused = 0;
    for seed in seeds.clone() {
        let circuit = Circuit::random(&mut Random(seed));
        let mut kernel = match Kernel::new(circuit.netlist(), &keep()) {
            Ok(kernel) => kernel,
            Err(LoadError::Supplies(..)) => {
                refused += 1;
                continue;
            }
            Err(error) => panic!("seed {seed}: {error}"),
        };
        assert_eq!(
            kernel.run_until(end, Work::new(u64::MAX)),
            RunStatus::Reached
        );
        let levels: Vec<_> = kernel.trace().iter().filter(|l| l.contains(':')).collect();
        let naive = simulate(&circuit, end);
        for (i, line) in naive.iter().enumerate() {
            assert_eq!(levels.get(i), Some(&line), "seed {seed}, change {i}");
        }
        assert_eq!(levels.len(), naive.len(), "seed {seed}");
    }
    assert!(
        refused < (seeds.end - seeds.start) / 10,
        "{refused} refused"
    );
}

#[test]
fn the_kernel_does_what_the_rules_say() {
    same_as_naive(0..2_000);
}

/// Does anything a behaviour can do, and more.
#[derive(Clone)]
struct Wild(Random);

fn wild_number(random: &mut Random) -> f64 {
    match random.below(8) {
        0 => f64::NAN,
        1 => f64::INFINITY,
        2 => -1.0,
        3 => f64::from_bits(random.next()),
        4 => 0.0,
        _ => random.below(1_000) as f64 / 100.0,
    }
}

fn wild_drive(random: &mut Random) -> Drive {
    let source = match random.below(3) {
        0 => Source::Low,
        1 => Source::High,
        _ => Source::Volts(wild_number(random)),
    };
    let siemens = wild_number(random);
    Drive { source, siemens }
}

/// From nothing to more than all of time.
fn wild_span(random: &mut Random) -> Span {
    Span::from_ps(random.next() >> random.below(64))
}

impl Behaviour for Wild {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        let random = &mut self.0;
        assert!(why.started() == (ctx.now() == SimTime::ZERO) || !why.started());
        for _ in 0..random.below(4) {
            let number = random.next() as u8 >> random.below(8);
            let after = Delay::new(wild_span(random));
            match random.below(6) {
                0 | 1 => ctx.drive(number, wild_drive(random), after),
                2 | 3 => ctx.wake(number, after),
                4 => ctx.cancel(number),
                _ => ctx.serial(number, ctx.bytes(number).len() as u8),
            }
            assert!(ctx.volts(number).is_finite() && ctx.control(number).is_finite());
            if random.one_in(20) {
                ctx.warn(wild_diagnostic(random));
            }
        }
    }

    fn view(&self, out: &mut ViewWriter<'_>) {
        out.number(self.0 .0 as u8, wild_number(&mut self.0.clone()));
        out.level((self.0 .0 >> 8) as u8, Level::High);
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

fn wild_diagnostic(random: &mut Random) -> Diagnostic {
    let code = ["A", "B"][random.below(2)];
    let pin = random.next() as u16 >> random.below(16);
    Diagnostic {
        code,
        severity: Severity::Error,
        pins: vec![pin],
        other: (pin % 4 == 1).then_some((PartIx(pin.into()), pin)),
        values: vec![wild_number(random)],
    }
}

/// A chip that keeps the rules of [`Core`] most of the time.
#[derive(Clone)]
struct WildChip {
    random: Random,
    pins: Vec<PinSpec>,
    next: SimTime,
    /// One in this many actions breaks a rule.
    breaks: usize,
    /// For what it samples: a stream of its own, so that what it does besides stays what it was.
    samples: Random,
}

impl Core for WildChip {
    fn pins(&self) -> &[PinSpec] {
        &self.pins
    }

    fn next_at(&self) -> SimTime {
        self.next
    }

    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop {
        let random = &mut self.random;
        while self.next <= limit {
            if work.is_empty() {
                return Stop::Budget;
            }
            work.take(1);
            let start = self.next;
            if random.one_in(self.breaks) {
                match random.below(5) {
                    0 => self.next = SimTime::from_ps(random.next() % (start.ps() + 1)),
                    1 => return Stop::Fault(CoreFault("broken")),
                    2 => return Stop::Limit,
                    3 => return Stop::Breakpoint,
                    _ => out.push(CoreOutput::Drive {
                        at: SimTime::from_ps(start.ps() / 2),
                        pin: PinIx(random.next() as u16),
                        drive: wild_drive(random),
                    }),
                }
            }
            self.next = self
                .next
                .after(Span::from_ps(1 + random.next() % 1_000_000));
            for _ in 0..random.below(4) {
                let at = start.after(wild_span(random));
                let pin = PinIx(random.below(self.pins.len().max(1)) as u16);
                out.push(match random.below(8) {
                    0 => CoreOutput::Note {
                        at,
                        what: wild_diagnostic(random),
                    },
                    1 => CoreOutput::Baud {
                        at,
                        uart: 0,
                        bit: wild_span(random),
                    },
                    _ => CoreOutput::Drive {
                        at,
                        pin,
                        drive: wild_drive(random),
                    },
                });
            }
            let random = &mut self.samples;
            if random.one_in(4) {
                let at = start.after(wild_span(random));
                let pin = PinIx(random.below(self.pins.len().max(1)) as u16);
                let ticket = random.below(3) as u16;
                out.push(CoreOutput::Sample { at, pin, ticket });
            }
            if !out.is_empty() {
                return Stop::Output;
            }
        }
        Stop::Limit
    }

    fn input(&mut self, at: SimTime, _pins: &[(PinIx, Level)]) {
        assert!(at < self.next);
        if self.random.one_in(self.breaks) {
            self.next = at;
        }
    }

    fn sampled(&mut self, _at: SimTime, _ticket: u16, volts: Option<f64>) {
        assert!(volts.is_none_or(f64::is_finite), "{volts:?}");
    }

    fn boxed_clone(&self) -> Option<Box<dyn Core>> {
        (!self.random.clone().one_in(10)).then(|| Box::new(self.clone()) as Box<dyn Core>)
    }
}

fn wild_name(random: &mut Random, right: &str) -> String {
    match random.below(1_000) {
        0 => String::new(),
        1 => "\u{202e}:\n".repeat(random.below(80)),
        2 => "p0".into(),
        _ => right.into(),
    }
}

fn wild_pins(random: &mut Random) -> Vec<PinSpec> {
    let most = if random.one_in(200) { 90 } else { 6 };
    (0..random.below(most))
        .map(|i| {
            let role = match random.below(24) {
                0 | 1 => PinRole::Supply,
                2 | 3 => PinRole::Ground,
                4 | 5 => PinRole::Observer,
                6 => PinRole::Rail([0.0, 5.0, -3.0, 1e6][random.below(4)]),
                7 if random.one_in(100) => PinRole::Rail(wild_number(random)),
                _ => PinRole::Io,
            };
            let sense = (!random.one_in(4)).then(|| Sense {
                fall: random.below(100) as f64 / 100.0,
                rise: if random.one_in(400) {
                    wild_number(random)
                } else {
                    1.0
                },
                of: [Of::Supply, Of::Volts][random.below(2)],
            });
            toys::pin(&wild_name(random, &format!("p{i}")), role, sense)
        })
        .collect()
}

fn wild_elements(random: &mut Random, pins: usize) -> Vec<ElementSpec> {
    let ohms = [0.0, 1e-3, 1.0, 220.0, 1e6, 1e12];
    let volts = [0.0, 1.5, 9.0, -5.0, 1e6];
    let most = if random.one_in(100) { 90 } else { 4 };
    let number = |random: &mut Random, from: &[f64]| {
        if random.one_in(300) {
            wild_number(random)
        } else {
            from[random.below(from.len())]
        }
    };
    let mut elements = Vec::new();
    while pins > 0 && elements.len() < most && !random.one_in(4) {
        let beyond = usize::from(random.one_in(300));
        elements.push(ElementSpec {
            a: random.below(pins + beyond) as u16,
            b: random.below(pins) as u16,
            what: match random.below(4) {
                0 => Conductor::Resistor(number(random, &ohms)),
                1 => Conductor::Switch {
                    ohms: number(random, &ohms),
                    closed: random.one_in(2),
                },
                2 => Conductor::Source {
                    volts: number(random, &volts),
                    ohms: number(random, &ohms),
                },
                _ => Conductor::Junction(Junction {
                    saturation: number(random, &[1e-40, 1e-20, 1e-14, 1e-3]),
                    emission: number(random, &[0.5, 1.0, 2.0, 10.0]),
                    ohms: number(random, &ohms[1..]),
                    breakdown: [None, Some(5.1), Some(1e4)][random.below(3)],
                }),
            },
            most_amps: [None, Some(0.0), Some(0.02)][random.below(3)],
            most_heat: random.one_in(3).then(|| Heat {
                watts: number(random, &[0.0, 1e-9, 0.25]),
                ohms: number(random, &ohms),
            }),
            most_reverse: None,
        });
    }
    elements
}

/// One in so many actions of a chip breaks a rule: most of them do, or few.
pub const BREAKS: [usize; 2] = [100, 10_000];

pub fn wild_netlist(random: &mut Random, elements: bool, breaks: [usize; 2]) -> Netlist {
    let mut netlist = Netlist::default();
    let mut names = Vec::new();
    for i in 0..random.below(9) {
        let id = wild_name(random, &format!("part{i}"));
        let pins = wild_pins(random);
        names.extend(pins.iter().map(|p| PinRef::new(&id, &p.name)));
        let number = pins.len();
        let mut joins = Vec::new();
        while !pins.is_empty() && random.one_in(3) {
            let beyond = usize::from(random.one_in(200));
            let join = (0..random.below(4)).map(|_| random.below(pins.len() + beyond) as u16);
            joins.push(join.collect());
        }
        let own = Random(random.next());
        let part = match random.below(4) {
            0 => PartSpec::metal(&id, pins, joins),
            1 => {
                let chip = WildChip {
                    samples: Random(own.0 ^ 0x5a3),
                    random: own,
                    pins,
                    next: SimTime::from_ps(random.next() % 1_000),
                    breaks: breaks[random.below(2)],
                };
                PartSpec::core(&id, Box::new(chip)).joined(joins)
            }
            _ => {
                let most = if random.one_in(200) { 40 } else { 3 };
                let controls = vec![0.0; random.below(most)];
                PartSpec::behaviour(&id, pins, Box::new(Wild(own)))
                    .joined(joins)
                    .controls(controls)
            }
        };
        netlist.parts.push(if elements {
            part.elements(wild_elements(random, number)).most_amps(0.04)
        } else {
            part
        });
    }
    if !names.is_empty() {
        for _ in 0..random.below(12) {
            let mut end = || names[random.below(names.len())].clone();
            let (a, b) = (end(), end());
            netlist.wires.push((a, b));
        }
        if random.one_in(300) {
            netlist
                .wires
                .push((PinRef::new("part0", "?"), names[0].clone()));
        }
        if random.one_in(20) {
            netlist.bauds.push(BaudLink {
                core: names[random.below(names.len())].part.clone(),
                uart: 0,
                part: names[random.below(names.len())].part.clone(),
                control: random.below(3) as u8,
            });
        }
    }
    netlist
}

/// How often it was refused, and how often a call has reached its end, was cut, or has failed.
type Ways = [u32; 4];

/// Whatever happens, every number that can be read is finite, and what flows into a net flows out again.
fn check_readings(kernel: &Kernel, seed: u64) {
    let mut nets: BTreeMap<NetIx, (Option<f64>, f64)> = BTreeMap::new();
    for part in (0..9).map(PartIx) {
        for pin in 0..90 {
            let Some(net) = kernel.net(part, pin) else {
                break;
            };
            assert!(kernel.net_volts(net).volts.is_finite(), "seed {seed}");
            let amps = kernel.pin_amps(part, pin);
            assert!(amps.is_none_or(f64::is_finite), "seed {seed}: {amps:?}");
            let sum = nets.entry(net).or_insert((Some(0.0), 0.0));
            sum.0 = sum.0.zip(amps).map(|(a, b)| a + b);
            sum.1 += amps.map_or(0.0, f64::abs);
        }
        for e in (0..90).map_while(|e| kernel.element(part, e)) {
            assert!(e.amps.is_finite() && e.amp_seconds.is_finite());
        }
    }
    for (sum, size) in nets.values().filter_map(|n| Some((n.0?, n.1))) {
        // The solver promises 1 pA and a millionth of the largest term, and leaks 1 pA per volt.
        assert!(
            sum.abs() <= 1e-5 + 1e-4 * size,
            "seed {seed}: {sum} of {size}"
        );
    }
}

fn wild_run(seed: u64, elements: bool, ways: &mut Ways) {
    let random = &mut Random(seed);
    let options = Options {
        limits: Limits {
            parts: if random.one_in(100) { 3 } else { 100 },
            planned_changes: [5, 1_000][random.below(2)],
            probe_points: 3,
            serial_bytes: 5,
            trace_lines: 7,
            probes: 2,
            ..Limits::default()
        },
        trace: [TraceMode::Off, TraceMode::Hash, TraceMode::Keep][random.below(3)],
        one_group: random.one_in(4),
    };
    let mut kernel = match Kernel::new(wild_netlist(random, elements, BREAKS), &options) {
        Ok(kernel) => kernel,
        Err(error) => {
            // Its text names the place, whatever that is.
            assert!(!error.to_string().is_empty());
            ways[0] += 1;
            return;
        }
    };
    let mut to = SimTime::ZERO;
    let mut done = SimTime::ZERO;
    for _ in 0..12 {
        to = to.after(wild_span(random));
        let budget = Work::new(random.next() % 300);
        ways[match kernel.run_until(to, budget) {
            RunStatus::Reached => 1,
            RunStatus::Budget(t) | RunStatus::Paused(t) => {
                assert!(done <= t && t <= to, "seed {seed}: {done} {t} {to}");
                done = t;
                2
            }
            RunStatus::Failed(t, _) => {
                assert!(done <= t, "seed {seed}: {done} {t}");
                3
            }
        }] += 1;
        let part = PartIx(random.below(9) as u32);
        match random.below(6) {
            0 => {
                let _ = kernel.probe(part, random.below(6) as u16, 1 << 40);
            }
            1 => {
                let value = ControlValue::Number(wild_number(random));
                let _ = kernel.input(part, random.below(3) as u8, value);
            }
            2 => {
                let value = ControlValue::Bytes(vec![1; random.below(9)]);
                let _ = kernel.input(part, random.below(3) as u8, value);
            }
            3 => {
                if let Some(copy) = kernel.try_clone() {
                    assert_eq!(copy.trace_hash(), kernel.trace_hash());
                    kernel = copy;
                }
            }
            4 => {
                let mut bytes = Vec::new();
                kernel.serial(part, 0, 0, &mut bytes);
                assert!(bytes.len() <= 5);
                kernel.frame(FrameMark(0), &mut bytes);
            }
            _ => {}
        }
        assert!(kernel.trace().len() <= 7);
        check_readings(&kernel, seed);
    }
}

/// Four times 30 000 seeds, side by side.
fn wild_runs(quarter: u64) {
    let mut ways = Ways::default();
    for seed in quarter * 30_000..(quarter + 1) * 30_000 {
        wild_run(seed, false, &mut ways);
    }
    // None of the ways is rare, or this would test less than it says.
    assert!(ways.iter().all(|&n| n > 1_500), "{ways:?}");
}

#[test]
fn hostile_circuits_with_elements() {
    let mut ways = Ways::default();
    for seed in 0..10_000 {
        wild_run(seed, true, &mut ways);
    }
    assert!(ways.iter().all(|&n| n > 100), "{ways:?}");
}

#[test]
fn hostile_circuits_1() {
    wild_runs(0);
}

#[test]
fn hostile_circuits_2() {
    wild_runs(1);
}

#[test]
fn hostile_circuits_3() {
    wild_runs(2);
}

#[test]
fn hostile_circuits_4() {
    wild_runs(3);
}
