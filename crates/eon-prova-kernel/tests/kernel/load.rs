// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What cannot be simulated is refused, with the place; and what is wrong but can be is reported.

use crate::toys::{self, counter, gate, pin, power, powered, wire, Logic, Walker, LOGIC};
use eon_prova_kernel::{
    Diagnostic, Kernel, Limits, LoadError, Netlist, Options, PartSpec, PinRef, PinRole, Raised,
    RunStatus, Sense, Work,
};
use eon_prova_time::{Freq, SimTime, Span};

fn buffer(id: &str) -> PartSpec {
    gate(id, Logic::Buffer, 1, Span::from_ns(8))
}

/// Two gates in a row, with power.
fn good() -> Netlist {
    let mut netlist = Netlist {
        parts: vec![power(), buffer("g1"), buffer("g2")],
        wires: vec![wire("g1:out", "g2:in0")],
        ..Netlist::default()
    };
    netlist.wires.extend(powered("g1"));
    netlist.wires.extend(powered("g2"));
    netlist
}

fn load_with(limits: Limits, change: impl FnOnce(&mut Netlist)) -> Result<Kernel, LoadError> {
    let mut netlist = good();
    change(&mut netlist);
    let options = Options {
        limits,
        ..Options::default()
    };
    Kernel::new(netlist, &options)
}

fn refused(change: impl FnOnce(&mut Netlist)) -> LoadError {
    load_with(Limits::default(), change).err().unwrap()
}

fn metal(pins: &[(&str, PinRole, Option<Sense>)], joins: Vec<Vec<u16>>) -> PartSpec {
    let pins = pins
        .iter()
        .map(|&(name, role, sense)| pin(name, role, sense));
    PartSpec::metal("m", pins.collect(), joins)
}

#[test]
fn a_good_circuit_loads() {
    let kernel = load_with(Limits::default(), |_| ()).unwrap();
    assert_eq!(kernel.groups(), 1);
    assert_eq!(kernel.pin(kernel.part("g1").unwrap(), "out"), Some(1));
    assert_eq!(kernel.part("g3"), None);
    let empty = Kernel::new(Netlist::default(), &Options::default());
    let end = SimTime::ZERO.after(Span::from_secs(1));
    let mut empty = empty.unwrap();
    assert_eq!(
        empty.run_until(end, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    // Even nothing cannot run for ever.
    assert!(matches!(
        empty.run_until(SimTime::NEVER, Work::new(1_000)),
        RunStatus::Budget(_)
    ));
}

#[test]
fn names_must_be_there_once_and_readable() {
    assert_eq!(
        refused(|n| n.parts.push(buffer("g1"))),
        LoadError::SamePart("g1".into())
    );
    for id in ["", "a b", "a:b", "\u{fc}", &"x".repeat(129)] {
        assert_eq!(
            refused(|n| n.parts.push(buffer(id))),
            LoadError::PartId(id.into())
        );
    }
    let rail = PinRole::Rail(0.0);
    let same = metal(
        &[("1", rail, None), ("2", rail, None), ("1", rail, None)],
        vec![],
    );
    assert_eq!(
        refused(|n| n.parts.push(same)),
        LoadError::SamePin(PinRef::new("m", "1"))
    );
    for name in ["", "a:b", "a b", "\n"] {
        let part = metal(&[(name, rail, None)], vec![]);
        assert_eq!(
            refused(|n| n.parts.push(part)),
            LoadError::PinName(PinRef::new("m", name))
        );
    }
    let wire_5 = refused(|n| n.wires.push(wire("g1:in0", "g9:in0")));
    let part = "g9".into();
    assert_eq!(wire_5, LoadError::UnknownPart { wire: 5, part });
    let wire_5 = refused(|n| n.wires.push(wire("g1:in7", "g2:in0")));
    let pin = PinRef::new("g1", "in7");
    assert_eq!(wire_5, LoadError::UnknownPin { wire: 5, pin });
    assert_eq!(wire_5.to_string(), "wire 5: no pin g1:in7");
}

#[test]
fn numbers_must_be_possible() {
    let bad = || LoadError::Number(PinRef::new("m", "x"));
    for volts in [f64::NAN, f64::INFINITY, -1e7] {
        let part = metal(&[("x", PinRole::Rail(volts), None)], vec![]);
        assert_eq!(refused(|n| n.parts.push(part)), bad());
    }
    for (fall, rise) in [(0.6, 0.3), (f64::NAN, 0.5), (0.1, f64::INFINITY)] {
        let sense = Sense {
            fall,
            rise,
            ..LOGIC
        };
        let part = metal(&[("x", PinRole::Io, Some(sense))], vec![]);
        assert_eq!(refused(|n| n.parts.push(part)), bad());
    }
    let part = metal(&[("x", PinRole::Io, None)], vec![vec![0, 1]]);
    assert_eq!(refused(|n| n.parts.push(part)), LoadError::Join("m".into()));
}

#[test]
fn a_net_has_one_supply_and_a_supply_no_driver() {
    let short = refused(|n| n.wires.push(wire("power:5V", "power:GND")));
    let (gnd, five) = (PinRef::new("power", "GND"), PinRef::new("power", "5V"));
    assert_eq!(short, LoadError::Supplies(gnd, five));
    // The same voltage twice is what the common ground of two boards is.
    let other = metal(&[("GND", PinRole::Rail(0.0), None)], vec![]);
    load_with(Limits::default(), |n| {
        n.parts.push(other);
        n.wires.push(wire("m:GND", "power:GND"));
    })
    .unwrap();
    let from_a_pin = refused(|n| {
        n.parts.push(buffer("g3"));
        n.wires
            .extend([wire("g3:VCC", "g2:out"), wire("g3:GND", "power:GND")]);
    });
    assert_eq!(
        from_a_pin,
        LoadError::SupplyNotFixed(PinRef::new("g3", "VCC"))
    );
}

#[test]
fn limits_are_checked_before_anything_is_built() {
    let limit = |change: fn(&mut Limits)| {
        let mut limits = Limits::default();
        change(&mut limits);
        match load_with(limits, |n| {
            let core = Walker::new(1, Freq::hz(1_000).unwrap());
            n.parts.push(PartSpec::core("w", Box::new(core)));
        }) {
            Err(LoadError::TooMany { what, part, .. }) => (what, part),
            other => panic!("{:?}", other.err()),
        }
    };
    assert_eq!(limit(|l| l.parts = 3), ("parts", None));
    assert_eq!(limit(|l| l.pins = 13), ("pins", None));
    assert_eq!(limit(|l| l.wires = 4), ("wires", None));
    assert_eq!(limit(|l| l.cores = 0), ("chips", None));
    let mut many: Vec<_> = (0..65).map(|i| toys::reading(&format!("p{i}"))).collect();
    let gate = |pins| PartSpec::behaviour("x", pins, Box::new(toys::Counter::default()));
    let what = "pins";
    let error = refused(|n| n.parts.push(gate(many.clone())));
    let part = Some("x".to_string());
    assert_eq!(
        error,
        LoadError::TooMany {
            what,
            limit: 64,
            part
        }
    );
    many.pop();
    load_with(Limits::default(), |n| n.parts.push(gate(many))).unwrap();
}

#[test]
fn a_part_without_power_is_reported_and_does_nothing() {
    let mut kernel = load_with(Limits::default(), |n| {
        n.parts.push(buffer("g3"));
        n.wires.push(wire("g3:GND", "power:GND"));
        n.wires.push(wire("g3:out", "g1:in0"));
    })
    .unwrap();
    let end = SimTime::ZERO.after(Span::from_ms(20));
    assert_eq!(
        kernel.run_until(end, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    let g3 = kernel.part("g3").unwrap();
    let codes = |d: &Raised| (d.what.code, d.part, d.what.pins.clone());
    let found: Vec<_> = kernel.diagnostics().iter().map(codes).collect();
    // Its output is connected and drives nothing, so what is behind it floats.
    let g1 = kernel.part("g1").unwrap();
    let floats = (Diagnostic::FLOATING_INPUT, g1, vec![0]);
    assert_eq!(found, [(Diagnostic::NOT_POWERED, g3, vec![3]), floats]);
}

/// The button without a resistor. A pin that nothing is connected to is no mistake.
#[test]
fn an_input_that_floats_is_reported_once_and_keeps_its_level() {
    let mut kernel = load_with(Limits::default(), |n| {
        n.parts.push(counter("c"));
        n.wires.extend(powered("c"));
        n.wires.push(wire("c:out", "g1:in0"));
    })
    .unwrap();
    let end = SimTime::ZERO.after(Span::from_ms(100));
    kernel.run_until(end, Work::new(u64::MAX));
    let [floats] = kernel.diagnostics() else {
        panic!("{:?}", kernel.diagnostics());
    };
    assert_eq!(floats.what.code, Diagnostic::FLOATING_INPUT);
    assert_eq!(kernel.id_of(floats.part), "c");
    assert_eq!((floats.count, floats.at.ps()), (1, 16_666_666_666));
}
