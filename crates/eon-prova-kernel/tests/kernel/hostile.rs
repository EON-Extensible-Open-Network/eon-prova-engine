// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Random circuits, right ones and wrong ones.

use crate::naive::{simulate, Circuit};
use crate::toys::{self, Random};
use eon_prova_kernel::{
    BaudLink, Behaviour, Causes, ControlValue, Core, CoreFault, CoreOutput, Ctx, Delay, Diagnostic,
    Drive, FrameMark, Kernel, Level, Limits, LoadError, Netlist, Of, Options, PartIx, PartSpec,
    PinIx, PinRef, PinRole, PinSpec, RunStatus, Sense, Severity, Source, Stop, TraceMode,
    ViewWriter, Work,
};
use eon_prova_time::{SimTime, Span};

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
    Diagnostic {
        code: ["A", "B"][random.below(2)],
        severity: Severity::Error,
        pins: vec![random.next() as u16 >> random.below(16)],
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

fn wild_netlist(random: &mut Random) -> Netlist {
    let mut netlist = Netlist::default();
    let mut names = Vec::new();
    for i in 0..random.below(9) {
        let id = wild_name(random, &format!("part{i}"));
        let pins = wild_pins(random);
        names.extend(pins.iter().map(|p| PinRef::new(&id, &p.name)));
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
                    random: own,
                    pins,
                    next: SimTime::from_ps(random.next() % 1_000),
                    breaks: [100, 10_000][random.below(2)],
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
        netlist.parts.push(part);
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

fn wild_run(seed: u64, ways: &mut Ways) {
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
    let mut kernel = match Kernel::new(wild_netlist(random), &options) {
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
    }
}

/// Four times 30 000 seeds, side by side.
fn wild_runs(quarter: u64) {
    let mut ways = Ways::default();
    for seed in quarter * 30_000..(quarter + 1) * 30_000 {
        wild_run(seed, &mut ways);
    }
    // None of the ways is rare, or this would test less than it says.
    assert!(ways.iter().all(|&n| n > 1_500), "{ways:?}");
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
