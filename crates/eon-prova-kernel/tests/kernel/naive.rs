// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The rules of docs/architecture.md, sections 1.2 and 4.2, done in the most direct way: no groups, no
//! queue, one action of one chip at a time, and every net solved again at every instant. What the kernel
//! does has to be the same.

use crate::toys::{self, Logic, Random, Walker, LOGIC, OUTPUT, WALKER_PINS};
use eon_prova_kernel::{
    Core, CoreOutput, Drive, Level, Netlist, PartSpec, PinIx, PinRef, Source, Work,
};
use eon_prova_time::{Freq, SimTime, Span};
use std::collections::BTreeMap;

#[derive(Clone)]
pub enum Kind {
    Gate {
        logic: Logic,
        inputs: u8,
        delay: Span,
    },
    Walker(Walker),
}

/// A circuit from which both simulators can be built.
#[derive(Clone, Default)]
pub struct Circuit {
    /// The bool: it has power.
    pub parts: BTreeMap<String, (Kind, bool)>,
    /// Between pins of the parts, or from one to `power`.
    pub wires: Vec<(PinRef, PinRef)>,
}

impl Circuit {
    pub fn random(random: &mut Random) -> Circuit {
        let mut circuit = Circuit::default();
        let mut pins = Vec::new();
        for i in 0..=random.below(6) {
            let id = format!("g{i}");
            let inputs = random.below(4) as u8;
            pins.extend((0..inputs).map(|n| format!("{id}:in{n}")));
            pins.push(format!("{id}:out"));
            let logic = [Logic::Buffer, Logic::Nand, Logic::Xor][random.below(3)];
            let kind = Kind::Gate {
                logic,
                inputs,
                delay: Span::from_ps(random.next() % 100_000),
            };
            circuit.parts.insert(id, (kind, !random.one_in(12)));
        }
        for i in 0..random.below(4) {
            let id = format!("w{i}");
            pins.extend((0..WALKER_PINS).map(|n| format!("{id}:p{n}")));
            let hz = [16_000_000, 8_000_000, 11_059_200, 32_768_000][random.below(4)];
            let freq = Freq::hz(hz)
                .unwrap()
                .off_by_ppm((random.next() % 200) as i32);
            let walker = Walker::new(random.next(), freq.unwrap());
            let powered = !random.one_in(12);
            circuit.parts.insert(id, (Kind::Walker(walker), powered));
        }
        for _ in 0..random.below(pins.len() + 1) {
            let a = &pins[random.below(pins.len())];
            let b = match random.below(16) {
                0 => "power:GND",
                1 => "power:5V",
                _ => &pins[random.below(pins.len())],
            };
            circuit.wires.push(toys::wire(a, b));
        }
        circuit
    }

    pub fn netlist(&self) -> Netlist {
        let mut netlist = Netlist {
            parts: vec![toys::power()],
            wires: self.wires.clone(),
            ..Netlist::default()
        };
        for (id, (kind, powered)) in &self.parts {
            netlist.parts.push(match kind {
                &Kind::Gate {
                    logic,
                    inputs,
                    delay,
                } => toys::gate(id, logic, inputs, delay),
                Kind::Walker(walker) => PartSpec::core(id, Box::new(walker.clone())),
            });
            if *powered {
                netlist.wires.extend(toys::powered(id));
            }
        }
        netlist
    }
}

struct Pin {
    name: String,
    part: usize,
    net: usize,
    reads: bool,
    drive: Drive,
    level: Level,
}

/// The pins in canonical order, with their nets, and the first pin of each part. Net 0 is the ground and
/// net 1 is 5 V.
fn pins(circuit: &Circuit) -> (Vec<Pin>, Vec<usize>) {
    let mut pins: Vec<Pin> = Vec::new();
    let mut first = Vec::new();
    for (part, (id, (kind, powered))) in circuit.parts.iter().enumerate() {
        first.push(pins.len());
        let names: Vec<(String, bool)> = match kind {
            Kind::Gate { inputs, .. } => (0..*inputs)
                .map(|n| (format!("in{n}"), true))
                .chain([("out".into(), false)])
                .collect(),
            Kind::Walker(_) => (0..WALKER_PINS).map(|n| (format!("p{n}"), true)).collect(),
        };
        for (name, reads) in names {
            pins.push(Pin {
                name: format!("{id}:{name}"),
                part,
                net: 2 + pins.len(),
                reads: reads && *powered,
                drive: Drive::OPEN,
                level: Level::Low,
            });
        }
    }
    for (a, b) in &circuit.wires {
        let net = |name: &PinRef| match name.to_string().as_str() {
            "power:GND" => 0,
            "power:5V" => 1,
            name => pins.iter().find(|p| p.name == name).unwrap().net,
        };
        let (a, b) = (net(a), net(b));
        for pin in pins.iter_mut().filter(|p| p.net == a || p.net == b) {
            pin.net = a.min(b);
        }
    }
    (pins, first)
}

/// All level changes up to `end`, one line each, in the order and the form of the trace.
pub fn simulate(circuit: &Circuit, end: SimTime) -> Vec<String> {
    let mut parts: Vec<(Kind, bool)> = circuit.parts.values().cloned().collect();
    let (mut pins, first) = pins(circuit);
    let mut lines = Vec::new();
    // What is planned: by time and pin, so that a later plan for the same moment wins.
    let mut planned: BTreeMap<(SimTime, usize), Drive> = BTreeMap::new();
    let mut outputs: Vec<Option<bool>> = vec![None; parts.len()];
    let mut t = SimTime::ZERO;
    loop {
        // Actions come before the changes of the same instant.
        for (part, (kind, _)) in parts.iter_mut().enumerate() {
            let Kind::Walker(walker) = kind else { continue };
            while walker.next_at() <= t {
                let mut out = Vec::new();
                walker.run(t, &mut Work::new(1), &mut out);
                for output in out {
                    if let CoreOutput::Drive { at, pin, drive } = output {
                        planned.insert((at, first[part] + usize::from(pin.0)), drive);
                    }
                }
            }
        }
        while let Some(change) = planned.first_entry().filter(|c| c.key().0 <= t) {
            let ((_, pin), drive) = change.remove_entry();
            pins[pin].drive = drive;
        }
        let mut changed: BTreeMap<usize, Vec<(PinIx, Level)>> = BTreeMap::new();
        let volts: Vec<Option<f64>> = pins.iter().map(|p| volts(&pins, &parts, p.net)).collect();
        for (pin, volts) in pins.iter_mut().zip(volts).filter(|(p, _)| p.reads) {
            let level = match volts {
                Some(v) if v >= 5.0 * LOGIC.rise => Level::High,
                Some(v) if v <= 5.0 * LOGIC.fall => Level::Low,
                _ => pin.level,
            };
            if level != pin.level {
                pin.level = level;
                lines.push(format!("{t} {} {level:?}", pin.name));
                changed.entry(pin.part).or_default();
            }
            if let Some(changed) = changed.get_mut(&pin.part) {
                changed.push((PinIx(0), level));
            }
        }
        for (part, (kind, _)) in parts.iter_mut().enumerate() {
            match kind {
                Kind::Walker(walker) if changed.contains_key(&part) => {
                    let of_part = pins[first[part]..].iter().take(WALKER_PINS.into());
                    let levels: Vec<_> =
                        of_part.zip(0..).map(|(p, n)| (PinIx(n), p.level)).collect();
                    walker.input(t, &levels);
                }
                Kind::Walker(_) => {}
                Kind::Gate {
                    logic,
                    inputs,
                    delay,
                } => {
                    let inputs = usize::from(*inputs);
                    let levels = pins[first[part]..].iter().take(inputs);
                    let out = logic.of(levels.map(|p| p.level.is_high()));
                    if outputs[part] != Some(out) {
                        outputs[part] = Some(out);
                        let pin = first[part] + inputs;
                        planned.retain(|p, _| p.1 != pin);
                        let delay = Span::from_ps(delay.ps().max(1_000));
                        planned.insert((t.after(delay), pin), toys::drive(out, OUTPUT));
                    }
                }
            }
        }
        let next = parts.iter().map(|(kind, _)| match kind {
            Kind::Walker(walker) => walker.next_at(),
            Kind::Gate { .. } => SimTime::NEVER,
        });
        let next = next.chain(planned.keys().map(|p| p.0)).min();
        match next {
            Some(next) if next <= end => t = next,
            _ => return lines,
        }
    }
}

fn volts(pins: &[Pin], parts: &[(Kind, bool)], net: usize) -> Option<f64> {
    if net < 2 {
        return Some(5.0 * net as f64);
    }
    let (mut amps, mut siemens) = (0.0, 0.0);
    for pin in pins.iter().filter(|p| p.net == net && parts[p.part].1) {
        siemens += pin.drive.siemens;
        if pin.drive.source == Source::High {
            amps += 5.0 * pin.drive.siemens;
        }
    }
    (siemens > 0.0).then(|| amps / siemens)
}
