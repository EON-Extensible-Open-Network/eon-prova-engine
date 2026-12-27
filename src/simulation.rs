// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a host does with a circuit that runs (docs/architecture.md, section 9).

use crate::library::{board_of, Assembly, Builder, Names};
use crate::{Circuit, LoadError, Metered, Notice, PartLibrary, ProgramProblem};
use eon_prova_kernel::{
    ControlValue, Edge, ElementReading, FrameMark, Held, InputError, InputEvent, Kernel, NetIx,
    Options, PartIx, PinRef, PinRole, PinSpec, ProbeError, ProbeId, Raised, RunStatus, SerialByte,
    Work,
};
use eon_prova_time::SimTime;
use std::collections::{BTreeMap, BTreeSet};

/// Something a person can move, or a serial port that takes bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub part: PartIx,
    pub number: u8,
}

/// A list that grows while the simulation runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamId {
    /// The bytes that this port of a part has given out.
    Serial(PartIx, u8),
    /// For each change of the level nine bytes: the time in picoseconds, little endian, and the level.
    Probe(ProbeId),
}

/// The net of a pin as it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinReading {
    /// Equal for pins that are one net.
    pub net: NetIx,
    pub volts: f64,
    /// How much the voltage can be trusted: a net that nothing holds has `Held::Not`.
    pub held: Held,
}

/// A circuit while it is simulated.
pub struct Simulation {
    pub(crate) kernel: Kernel,
    pub(crate) names: Names,
    /// The pins of the nets that a board's header or a supply is on.
    pub(crate) headers: BTreeMap<NetIx, Vec<PinRef>>,
    /// The pins of a board's parts at each of its headers ([`Names::behind`]).
    pub(crate) behind: BTreeMap<PinRef, BTreeSet<PinRef>>,
    /// The pins that the project's connections name.
    pub(crate) wired: BTreeSet<PinRef>,
    pub(crate) metered: Vec<Metered>,
}

impl Simulation {
    /// What is wrong with the circuit but does not keep it from running comes as [`Notice`]s. What turns out
    /// when it runs, a chip without supply for example, is in [`Simulation::diagnostics`].
    pub fn new(
        circuit: &Circuit,
        library: &PartLibrary,
        options: &Options,
    ) -> Result<(Simulation, Vec<Notice>), LoadError> {
        let too_many = |what, limit| {
            Err(eon_prova_kernel::LoadError::TooMany {
                what,
                limit,
                part: None,
            }
            .into())
        };
        let limits = &options.limits;
        // The kernel looks at the rest, but by then all of it exists.
        if circuit.parts.len() > limits.parts {
            return too_many("parts", limits.parts);
        }
        if circuit.connections.len() > limits.wires {
            return too_many("wires", limits.wires);
        }
        let mut programs = BTreeMap::new();
        for (part, image) in &circuit.programs {
            if programs.insert(part.as_str(), image).is_some() {
                return Err(wrong_program(part, ProgramProblem::Two));
            }
        }
        let mut assembly = Assembly {
            seed: circuit.seed,
            ..Assembly::default()
        };
        assembly.netlist.wires.clone_from(&circuit.connections);
        let mut notices = Vec::new();
        for spec in &circuit.parts {
            let letter = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
            if !(1..=64).contains(&spec.id.len()) || !spec.id.bytes().all(letter) {
                return Err(LoadError::PartId(spec.id.clone()));
            }
            if spec.kind == "unsupported" {
                notices.push(Notice::Unsupported {
                    part: spec.id.clone(),
                });
                unsupported(&mut assembly, &spec.id, &circuit.connections);
                continue;
            }
            let kind = library
                .get(&spec.kind)
                .ok_or_else(|| LoadError::UnknownType {
                    part: spec.id.clone(),
                    kind: spec.kind.clone(),
                })?;
            let program = programs.remove(spec.id.as_str());
            let mut builder = Builder::new(spec, kind.about, program, &mut assembly);
            (kind.build)(&mut builder)?;
            builder.finish()?;
            if assembly.cores > limits.cores {
                return too_many("chips", limits.cores);
            }
        }
        if let Some((part, _)) = programs.pop_first() {
            return Err(wrong_program(part, ProgramProblem::NoChip));
        }
        // The kernel knows the main names only.
        for (a, b) in &mut assembly.netlist.wires {
            for pin in [a, b] {
                if let Some(name) = assembly.names.aliases.get(pin) {
                    pin.clone_from(name);
                }
            }
        }
        let wires = assembly.netlist.wires.clone();
        // The first ones are those of the project.
        let project = wires[..circuit.connections.len()].iter();
        let named = project.flat_map(|(a, b)| [a.clone(), b.clone()]).collect();
        let kernel = Kernel::new(assembly.netlist, options)?;
        let behind = assembly.names.behind(&wires);
        let headers = headers(&kernel, &assembly.names, wires);
        let simulation = Simulation {
            kernel,
            names: assembly.names,
            headers,
            behind,
            wired: named,
            metered: Vec::new(),
        };
        notices.append(&mut assembly.notices);
        Ok((simulation, notices))
    }

    /// Runs up to and including `end`, or until the work is spent. Where it is cut never changes a result.
    pub fn run_until(&mut self, end: SimTime, budget: Work) -> RunStatus {
        self.kernel.run_until(end, budget)
    }

    // What comes from outside

    /// A control by the id of the part and its name, for example `serial` or `reset` of an Uno.
    pub fn control(&self, part: &str, name: &str) -> Option<Control> {
        let key = (part.to_owned(), name.to_owned());
        let (part, number) = self.names.controls.get(&key)?;
        let part = self.kernel.part(part)?;
        let number = *number;
        Some(Control { part, number })
    }

    /// Something changes now: right after everything that is already done. The answer is that instant.
    pub fn input(&mut self, control: Control, value: ControlValue) -> Result<SimTime, InputError> {
        self.kernel.input(control.part, control.number, value)
    }

    /// The same for an instant that is still to come: this replays a recording.
    pub fn input_at(&mut self, event: InputEvent) -> Result<(), InputError> {
        self.kernel.input_at(event)
    }

    /// Everything that came from outside. With the circuit it is a full replay.
    pub fn recording(&self) -> &[InputEvent] {
        self.kernel.recording()
    }

    // What a host can see. None of it changes anything in the circuit.

    /// The value in force of a limit of a part ([`crate::limits`]): what the project says, or the default. `None`:
    /// there is no such part, or its type has no such limit.
    pub fn limit(&self, part: &str, attribute: &str) -> Option<f64> {
        let mut own = self.names.limits.get(part)?.iter();
        own.find(|(name, _)| *name == attribute).map(|l| l.1)
    }

    /// The net of a pin and its voltage, by the names of the project. `None`: there is no such pin.
    pub fn pin(&self, pin: &PinRef) -> Option<PinReading> {
        let (part, number) = self.place(pin)?;
        let net = self.kernel.net(part, number)?;
        let reading = self.kernel.net_volts(net);
        Some(PinReading {
            net,
            volts: reading.volts,
            held: reading.held,
        })
    }

    /// Amperes from the part into the net at this pin.
    ///
    /// A pin of a board's header carries what the board sends through it: for a signal, what the chips
    /// behind it give, also if another pin of the board is on the same net, and for `GND`, `5V` and `3.3V` what comes back from everything else on the net. The
    /// pins of one of these rails are one piece of metal, so each answers with the total. `None`: there is
    /// no such pin, or several supplies share the current in a way that ideal ones do not know.
    pub fn pin_amps(&self, pin: &PinRef) -> Option<f64> {
        let pin = self.names.canonical(pin);
        let (part, number) = self.place(pin)?;
        if !self.names.boards.contains(&pin.part) {
            return self.kernel.pin_amps(part, number);
        }
        if !self.names.rails.contains(pin) {
            let main = self.names.same.get(pin).unwrap_or(pin);
            let mut sum = 0.0;
            for inner in self.behind.get(main).into_iter().flatten() {
                let (part, number) = self.place(inner)?;
                sum += self.kernel.pin_amps(part, number)?;
            }
            return Some(sum);
        }
        let net = self.kernel.net(part, number)?;
        let members = self.headers.get(&net).map_or(&[][..], Vec::as_slice);
        let counted = members.iter().filter(|member| {
            let own = board_of(&member.part) == pin.part;
            // Of the board's own only what its chips drive counts, not their supplies.
            let driven =
                own && !self.names.rails.contains(member) && !self.names.supplies.contains(member);
            driven || !own
        });
        let mut sum = 0.0;
        for member in counted {
            let (part, number) = self.place(member)?;
            sum += self.kernel.pin_amps(part, number)?;
        }
        Some(0.0 - sum)
    }

    /// The current through an element of a part, its ampere-seconds since the start and the time they
    /// belong to. A `resistor` and an `led` have element 0.
    pub fn element(&self, part: &str, number: u16) -> Option<ElementReading> {
        self.kernel.element(self.kernel.part(part)?, number)
    }

    pub(crate) fn place(&self, pin: &PinRef) -> Option<(PartIx, u16)> {
        let pin = self.names.canonical(pin);
        let part = self.kernel.part(&pin.part)?;
        Some((part, self.kernel.pin(part, &pin.pin)?))
    }

    /// Appends every view that has changed in a closing after `since` ([`Kernel::frame`]).
    pub fn frame(&self, since: FrameMark, out: &mut Vec<u8>) -> FrameMark {
        self.kernel.frame(since, out)
    }

    /// From now on the last `depth` changes of the level of a pin are kept. A pin of a board is the one of the
    /// chip behind it.
    pub fn probe(&mut self, pin: &PinRef, depth: usize) -> Result<ProbeId, ProbeError> {
        let pin = self.names.canonical(pin);
        let pin = self.names.pins.get(pin).unwrap_or(pin);
        let part = self.kernel.part(&pin.part);
        let place = part.and_then(|part| Some((part, self.kernel.pin(part, &pin.pin)?)));
        let (part, pin) = place.ok_or(ProbeError::UnknownPin)?;
        self.kernel.probe(part, pin, depth)
    }

    /// What a probe has seen, from position `since` on. The answer is the position for the next call.
    pub fn edges(&self, probe: ProbeId, since: u64, out: &mut Vec<Edge>) -> u64 {
        self.kernel.edges(probe, since, out)
    }

    /// The serial monitor of a part.
    pub fn monitor(&self, part: &str) -> Option<StreamId> {
        let (part, uart) = self.names.monitors.get(part)?;
        Some(StreamId::Serial(self.kernel.part(part)?, *uart))
    }

    /// Appends what a stream has from position `since` on, and returns the position for the next call. If
    /// that is further than what was appended, the oldest is lost.
    pub fn stream(&self, stream: StreamId, since: u64, out: &mut Vec<u8>) -> u64 {
        match stream {
            StreamId::Serial(part, uart) => self.kernel.serial(part, uart, since, out),
            StreamId::Probe(probe) => {
                let mut edges = Vec::new();
                let end = self.kernel.edges(probe, since, &mut edges);
                for edge in edges {
                    out.extend(edge.at.ps().to_le_bytes());
                    out.push(u8::from(edge.level.is_high()));
                }
                end
            }
        }
    }

    /// The bytes of a serial stream with their times. On the board they are complete in the middle of the stop
    /// bit; [`SerialByte::began`] is the edge of the start bit, and that is the instant in which the program
    /// has written the byte to its register. A probe has none.
    pub fn serial(&self, stream: StreamId, since: u64, out: &mut Vec<SerialByte>) -> u64 {
        match stream {
            StreamId::Serial(part, uart) => self.kernel.serial_times(part, uart, since, out),
            StreamId::Probe(_) => 0,
        }
    }

    /// In the order of their first times. The list only grows, but the counts in it change.
    pub fn diagnostics(&self) -> &[Raised] {
        self.kernel.diagnostics()
    }

    /// Equal for equal behaviour.
    pub fn trace_hash(&self) -> u64 {
        self.kernel.trace_hash()
    }

    /// One line for each entry, with [`eon_prova_kernel::TraceMode::Keep`].
    pub fn trace(&self) -> &[String] {
        self.kernel.trace()
    }

    /// The number of a part or an inner part, for example `uno/mcu`.
    pub fn part(&self, id: &str) -> Option<PartIx> {
        self.kernel.part(id)
    }

    pub fn id_of(&self, part: PartIx) -> &str {
        self.kernel.id_of(part)
    }

    /// How many groups of parts there are that cannot influence each other.
    pub fn groups(&self) -> usize {
        self.kernel.groups()
    }

    /// A second simulation in the same state; `None` if a chip cannot be copied.
    pub fn try_clone(&self) -> Option<Simulation> {
        Some(Simulation {
            kernel: self.kernel.try_clone()?,
            names: self.names.clone(),
            headers: self.headers.clone(),
            behind: self.behind.clone(),
            wired: self.wired.clone(),
            metered: self.metered.clone(),
        })
    }
}

/// Every pin that a wire names, and every end of an element behind metal inside a part, on the nets that have
/// a board's header or a supply. Other pins carry nothing.
fn headers(
    kernel: &Kernel,
    names: &Names,
    wires: Vec<(PinRef, PinRef)>,
) -> BTreeMap<NetIx, Vec<PinRef>> {
    let boards = &names.boards;
    let mut pins: BTreeSet<PinRef> = wires.into_iter().flat_map(|(a, b)| [a, b]).collect();
    pins.extend(names.ends.iter().cloned());
    let net = |pin: &PinRef| {
        let part = kernel.part(&pin.part)?;
        kernel.net(part, kernel.pin(part, &pin.pin)?)
    };
    let holds = |pin: &PinRef| {
        let part = kernel.part(&pin.part);
        let place = part.and_then(|part| Some((part, kernel.pin(part, &pin.pin)?)));
        place.is_some_and(|(part, pin)| kernel.holds(part, pin))
    };
    let header = pins.iter();
    let header = header.filter(|pin| boards.contains(&pin.part) || holds(pin));
    let mut nets: BTreeMap<NetIx, Vec<PinRef>> =
        header.filter_map(net).map(|n| (n, Vec::new())).collect();
    for pin in pins {
        if let Some(members) = net(&pin).and_then(|n| nets.get_mut(&n)) {
            members.push(pin);
        }
    }
    nets
}

/// A part that nobody knows: the pins that wires name, and nothing inside.
fn unsupported(assembly: &mut Assembly, id: &str, connections: &[(PinRef, PinRef)]) {
    let ends = connections.iter().flat_map(|(a, b)| [a, b]);
    let names: BTreeSet<&str> = ends
        .filter(|p| p.part == id)
        .map(|p| p.pin.as_str())
        .collect();
    let pins = names.into_iter().map(|name| PinSpec {
        name: name.into(),
        role: PinRole::Io,
        sense: None,
    });
    let part = eon_prova_kernel::PartSpec::metal(id, pins.collect(), Vec::new());
    assembly.netlist.parts.push(part);
}

fn wrong_program(part: &str, problem: ProgramProblem) -> LoadError {
    let part = part.into();
    LoadError::Program { part, problem }
}
