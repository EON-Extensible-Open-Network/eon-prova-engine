// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a host does with a circuit that runs (docs/architecture.md, section 9).

use crate::library::{Assembly, Builder, Names};
use crate::{Circuit, LoadError, Notice, PartLibrary, ProgramProblem};
use eon_prova_kernel::{
    ControlValue, Edge, FrameMark, InputError, InputEvent, Kernel, Options, PartIx, PinRef,
    ProbeError, ProbeId, Raised, RunStatus, SerialByte, Work,
};
use eon_prova_time::SimTime;
use std::collections::BTreeMap;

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

/// A circuit while it is simulated.
pub struct Simulation {
    kernel: Kernel,
    names: Names,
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
        let mut assembly = Assembly::default();
        assembly.netlist.wires.clone_from(&circuit.connections);
        for spec in &circuit.parts {
            let letter = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
            if !(1..=64).contains(&spec.id.len()) || !spec.id.bytes().all(letter) {
                return Err(LoadError::PartId(spec.id.clone()));
            }
            let build = library
                .get(&spec.kind)
                .ok_or_else(|| LoadError::UnknownType {
                    part: spec.id.clone(),
                    kind: spec.kind.clone(),
                })?;
            let program = programs.remove(spec.id.as_str());
            let mut builder = Builder::new(spec, program, &mut assembly);
            build(&mut builder)?;
            builder.finish()?;
            if assembly.cores > limits.cores {
                return too_many("chips", limits.cores);
            }
        }
        if let Some((part, _)) = programs.pop_first() {
            return Err(wrong_program(part, ProgramProblem::NoChip));
        }
        let kernel = Kernel::new(assembly.netlist, options)?;
        let simulation = Simulation {
            kernel,
            names: assembly.names,
        };
        Ok((simulation, assembly.notices))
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

    /// Appends every view that has changed in a closing after `since` ([`Kernel::frame`]).
    pub fn frame(&self, since: FrameMark, out: &mut Vec<u8>) -> FrameMark {
        self.kernel.frame(since, out)
    }

    /// From now on the last `depth` changes of the level of a pin are kept. A pin of a board is the one of the
    /// chip behind it.
    pub fn probe(&mut self, pin: &PinRef, depth: usize) -> Result<ProbeId, ProbeError> {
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
        })
    }
}

fn wrong_program(part: &str, problem: ProgramProblem) -> LoadError {
    let part = part.into();
    LoadError::Program { part, problem }
}
