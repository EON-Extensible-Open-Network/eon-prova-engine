// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! A chip that cannot go on, or that breaks a rule, stops the simulation at one time that does not depend
//! on how it was run.

use crate::toys::{self, reading, Random, Walker, OUTPUT};
use eon_prova_kernel::{
    BaudLink, Contract, Core, CoreFault, CoreOutput, Drive, Fault, Kernel, Level, Limits, Netlist,
    Options, PartIx, PartSpec, PinIx, PinSpec, RunStatus, Stop, TraceMode, Work,
};
use eon_prova_time::{Freq, SimTime, Span};

/// Changes its pin every microsecond, and does one of these things in the action at 30 us.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Trick {
    Fault,
    GoBack,
    StopEarly,
    WakeEarly,
    SpeakOfThePast,
    ForeignPin,
    TooMany,
    Breakpoint,
    /// From then on it says that it has done something, and has not.
    Idle,
    /// Allowed: it tells its baud rate.
    Baud,
}

#[derive(Clone)]
struct Odd {
    pins: Vec<PinSpec>,
    next: SimTime,
    trick: Trick,
    done: bool,
}

const MOMENT: SimTime = SimTime::from_ps(30_000_000);
const STEP: Span = Span::from_us(1);

impl Core for Odd {
    fn pins(&self) -> &[PinSpec] {
        &self.pins
    }

    fn next_at(&self) -> SimTime {
        self.next
    }

    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop {
        if self.next > limit {
            return Stop::Limit;
        }
        let at = self.next;
        if at == MOMENT && self.trick == Trick::Idle {
            return Stop::Output;
        }
        work.take(1);
        let mut say = |at, pin| {
            let (pin, drive) = (PinIx(pin), Drive::high(OUTPUT));
            out.push(CoreOutput::Drive { at, pin, drive });
        };
        if at == MOMENT && !self.done {
            self.done = true;
            match self.trick {
                Trick::Fault => {
                    self.done = false;
                    return Stop::Fault(CoreFault("Burnt"));
                }
                Trick::GoBack => {
                    self.next = SimTime::from_ps(1);
                    return Stop::Output;
                }
                Trick::StopEarly => return Stop::Limit,
                Trick::SpeakOfThePast => say(SimTime::from_ps(7), 0),
                Trick::ForeignPin => say(at, 9),
                Trick::TooMany => (0..20).for_each(|i| say(at.after(Span::from_ps(i)), 0)),
                Trick::Breakpoint => return Stop::Breakpoint,
                Trick::Baud => out.push(CoreOutput::Baud {
                    at,
                    uart: 0,
                    bit: Span::from_us(104),
                }),
                Trick::WakeEarly | Trick::Idle => {}
            }
        } else {
            let high = (at.ps() / STEP.ps()).is_multiple_of(2);
            let drive = toys::drive(high, OUTPUT);
            let pin = PinIx(0);
            out.push(CoreOutput::Drive { at, pin, drive });
        }
        self.next = at.after(STEP);
        Stop::Output
    }

    fn input(&mut self, at: SimTime, _pins: &[(PinIx, Level)]) {
        if self.trick == Trick::WakeEarly && at == MOMENT {
            self.next = at;
        }
    }

    fn boxed_clone(&self) -> Option<Box<dyn Core>> {
        None
    }
}

/// The odd chip, one with the id `busy`, and a counter that listens to the odd one.
fn circuit(trick: Trick, busy: &str) -> Netlist {
    let mut netlist = Netlist::default();
    let mut pins = vec![reading("p")];
    pins.extend(toys::supplies());
    let odd = Odd {
        pins,
        next: SimTime::ZERO,
        trick,
        done: trick == Trick::WakeEarly,
    };
    let walker = Walker::new(3, Freq::hz(16_000_000).unwrap());
    netlist.parts = vec![
        toys::power(),
        PartSpec::core("odd", Box::new(odd)),
        PartSpec::core(busy, Box::new(walker)),
        toys::counter("count"),
    ];
    for id in ["odd", busy, "count"] {
        netlist.wires.extend(toys::powered(id));
    }
    netlist.wires.push(toys::wire("odd:p", "count:in"));
    netlist.bauds.push(BaudLink {
        core: "odd".into(),
        uart: 0,
        part: "count".into(),
        control: 0,
    });
    netlist
}

fn options(one_group: bool) -> Options {
    Options {
        limits: Limits {
            planned_changes: 10,
            ..Limits::default()
        },
        trace: TraceMode::Keep,
        one_group,
    }
}

/// The group of the odd chip runs after the other one, or before it.
#[test]
fn a_fault_has_one_time_and_one_trace_before_it() {
    faults(PartIx(2), "busy");
    faults(PartIx(1), "zebra");
}

fn faults(odd: PartIx, busy: &str) {
    let contract = |what| Fault::Contract(odd, what);
    let next = MOMENT.after(Span::from_ps(1));
    for (trick, at, fault) in [
        (Trick::Fault, MOMENT, Fault::Core(odd, "Burnt")),
        (Trick::StopEarly, MOMENT, contract(Contract::StoppedEarly)),
        (Trick::GoBack, MOMENT, contract(Contract::WentBack)),
        (Trick::WakeEarly, next, contract(Contract::ActsTooEarly)),
        (
            Trick::SpeakOfThePast,
            MOMENT,
            contract(Contract::OutputInThePast),
        ),
        (Trick::ForeignPin, MOMENT, contract(Contract::UnknownPin)),
        (Trick::TooMany, MOMENT, contract(Contract::TooManyOutputs)),
    ] {
        let mut random = Random(1);
        let mut first: Option<Vec<String>> = None;
        for i in 0..8 {
            let mut kernel = Kernel::new(circuit(trick, busy), &options(i % 2 == 1)).unwrap();
            let mut to = SimTime::ZERO;
            let status = loop {
                // The first two in one go; the others in slices and budgets.
                let work = if i < 2 { u64::MAX } else { random.next() % 200 };
                to = to.after(Span::from_ps(random.next() % 10_000_000));
                let to = if i < 2 { SimTime::NEVER } else { to };
                let status = kernel.run_until(to, Work::new(work));
                if matches!(status, RunStatus::Failed(..)) {
                    break status;
                }
            };
            assert_eq!(status, RunStatus::Failed(at, fault), "{trick:?}");
            // It stays like that and stays readable.
            assert_eq!(kernel.run_until(SimTime::NEVER, Work::new(9)), status);
            let trace = kernel.trace().to_vec();
            assert!(trace.len() > 40);
            assert_eq!(first.get_or_insert(trace.clone()), &trace, "{trick:?} {i}");
        }
    }
}

#[test]
fn a_breakpoint_pauses_and_goes_on() {
    let end = SimTime::ZERO.after(Span::from_us(50));
    let mut kernel = Kernel::new(circuit(Trick::Breakpoint, "busy"), &options(true)).unwrap();
    let paused = kernel.run_until(end, Work::new(u64::MAX));
    assert_eq!(paused, RunStatus::Paused(SimTime::from_ps(MOMENT.ps() - 1)));
    assert_eq!(
        kernel.run_until(end, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    assert!(kernel.try_clone().is_none(), "this chip cannot be copied");
}

#[test]
fn a_chip_that_does_nothing_for_ever_spends_the_budget() {
    let mut kernel = Kernel::new(circuit(Trick::Idle, "busy"), &options(false)).unwrap();
    let status = kernel.run_until(SimTime::NEVER, Work::new(100_000));
    assert_eq!(status, RunStatus::Budget(SimTime::from_ps(MOMENT.ps() - 1)));
}

#[test]
fn the_length_of_a_bit_reaches_the_monitor() {
    let mut kernel = Kernel::new(circuit(Trick::Baud, "busy"), &options(false)).unwrap();
    let end = SimTime::ZERO.after(Span::from_us(50));
    assert_eq!(
        kernel.run_until(end, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    // 104 us are more than the 0.5 at which the counter sets its pin.
    let line = format!("{} count:out High", MOMENT.after(Span::from_ns(1)));
    assert!(kernel.trace().contains(&line));
}

/// Until a probe is there nobody keeps the levels of its pin, if there is no trace. That must not show.
#[test]
fn a_probe_begins_when_it_is_made_whatever_is_traced() {
    let mut seen = 0;
    for budget in 1..200 {
        let edges = [TraceMode::Off, TraceMode::Hash].map(|trace| {
            let options = Options {
                trace,
                ..options(false)
            };
            let mut kernel = Kernel::new(circuit(Trick::Baud, "busy"), &options).unwrap();
            let end = SimTime::ZERO.after(Span::from_us(50));
            kernel.run_until(end, Work::new(budget));
            let part = kernel.part("busy").unwrap();
            let probe = kernel.probe(part, 1, 1_000).unwrap();
            kernel.run_until(end, Work::new(u64::MAX));
            let mut edges = Vec::new();
            kernel.edges(probe, 0, &mut edges);
            edges
        });
        assert_eq!(edges[0], edges[1], "{budget}");
        seen += edges[0].len();
    }
    assert!(seen > 200, "{seen}");
}
