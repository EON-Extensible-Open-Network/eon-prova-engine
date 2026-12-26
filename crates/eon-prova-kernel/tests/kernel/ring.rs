// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! A loop of gates is an oscillator, not a hang (docs/architecture.md, section 1.2).

use crate::toys::{self, Logic};
use eon_prova_kernel::{ControlValue, Diagnostic, Kernel, Netlist, Options, RunStatus, Work};
use eon_prova_time::{SimTime, Span};

fn ring(delays_ps: &[u64]) -> Netlist {
    let mut netlist = Netlist::default();
    netlist.parts.push(toys::power());
    for (i, &ps) in delays_ps.iter().enumerate() {
        let id = format!("not{i}");
        let gate = toys::gate(&id, Logic::Nand, 1, Span::from_ps(ps));
        netlist.parts.push(gate);
        netlist.wires.extend(toys::powered(&id));
        let next = format!("not{}:in0", (i + 1) % delays_ps.len());
        netlist.wires.push(toys::wire(&format!("{id}:out"), &next));
    }
    netlist
}

fn at(span: Span) -> SimTime {
    SimTime::ZERO.after(span)
}

/// The times between the level changes of an input, from 1 to 4 microseconds.
fn periods(kernel: &mut Kernel, id: &str) -> Vec<Span> {
    let part = kernel.part(id).unwrap();
    kernel.run_until(at(Span::from_us(1)), Work::new(u64::MAX));
    let probe = kernel.probe(part, 0, 1_000).unwrap();
    let end = at(Span::from_us(4));
    assert_eq!(
        kernel.run_until(end, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    let mut edges = Vec::new();
    kernel.edges(probe, 0, &mut edges);
    assert!(edges.len() > 100);
    assert!(edges.windows(2).all(|e| e[0].level != e[1].level));
    edges.windows(2).map(|e| e[1].at.since(e[0].at)).collect()
}

/// As in a real circuit, the first gate has a second input that lets the ring go: one edge runs around.
#[test]
fn three_inverters_swing_with_six_delays() {
    let mut netlist = ring(&[8_000, 8_000]);
    netlist
        .parts
        .push(toys::gate("start", Logic::Nand, 2, Span::from_ns(8)));
    netlist.parts.push(toys::counter("switch"));
    netlist.wires.extend(toys::powered("start"));
    netlist.wires.extend(toys::powered("switch"));
    netlist.wires.retain(|w| w.1.to_string() != "not0:in0");
    netlist.wires.extend([
        toys::wire("not1:out", "start:in0"),
        toys::wire("switch:out", "start:in1"),
        toys::wire("start:out", "not0:in0"),
    ]);
    let mut kernel = Kernel::new(netlist, &Options::default()).unwrap();
    kernel.run_until(at(Span::from_ns(100)), Work::new(u64::MAX));
    let switch = kernel.part("switch").unwrap();
    kernel.input(switch, 0, ControlValue::Number(1.0)).unwrap();
    let periods = periods(&mut kernel, "start");
    assert!(periods.iter().all(|&p| p == Span::from_ns(3 * 8)));
}

/// No two real gates are equal. Then the ring finds its frequency by itself when it gets power, because
/// a gate swallows pulses that are shorter than its delay.
#[test]
fn unequal_gates_need_no_start() {
    let mut kernel = Kernel::new(ring(&DELAYS), &Options::default()).unwrap();
    let periods = periods(&mut kernel, "not1");
    let round = Span::from_ps(DELAYS.iter().sum());
    assert!(periods.iter().all(|&p| p == round));
}

/// Gates that are equal to the picosecond and get power at the same instant all switch together, each
/// after one delay, for ever. That is what the rules say, and no circuit on a table does it.
#[test]
fn equal_gates_that_start_together_stay_together() {
    let mut kernel = Kernel::new(ring(&[8_000; 3]), &Options::default()).unwrap();
    let periods = periods(&mut kernel, "not1");
    assert!(periods.iter().all(|&p| p == Span::from_ns(8)));
}

const DELAYS: [u64; 3] = [8_000, 8_300, 7_800];

#[test]
fn it_returns_on_its_budget_and_is_reported_once() {
    let mut kernel = Kernel::new(ring(&DELAYS), &Options::default()).unwrap();
    let end = at(Span::from_secs(1_000));
    let mut done = SimTime::ZERO;
    let mut calls = 0;
    while kernel.diagnostics().len() < 3 {
        let RunStatus::Budget(t) = kernel.run_until(end, Work::new(100_000)) else {
            panic!("a thousand seconds within {calls} calls");
        };
        assert!(t > done);
        done = t;
        calls += 1;
        assert!(calls < 50);
    }
    let mut parts: Vec<u32> = kernel.diagnostics().iter().map(|d| d.part.0).collect();
    parts.sort_unstable();
    assert_eq!(parts, [0, 1, 2]);
    for raised in kernel.diagnostics() {
        assert_eq!(raised.what.code, Diagnostic::FAST_OSCILLATION);
        assert_eq!(raised.what.pins, [0]);
        let hertz = 1.0 / (2.0 * 24.1e-9);
        assert!((raised.what.values[0] / hertz - 1.0).abs() < 1e-3);
    }
    kernel.run_until(end, Work::new(2_000_000));
    assert_eq!(kernel.diagnostics().len(), 3);
}

/// 10^7 reactions per second are allowed. Here every gate reacts once in 100.5 ns.
#[test]
fn a_slower_one_is_not_reported() {
    let delays = [20_000, 20_500, 19_500, 20_200, 20_300];
    let mut kernel = Kernel::new(ring(&delays), &Options::default()).unwrap();
    let end = at(Span::from_ms(20));
    assert_eq!(
        kernel.run_until(end, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    assert_eq!(kernel.diagnostics(), []);
}
