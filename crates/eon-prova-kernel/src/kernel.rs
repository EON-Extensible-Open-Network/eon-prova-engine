// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! All groups together, and what a host sees of them (docs/architecture.md, sections 4.2, 6 and 9).

use crate::group::{End, Flow, Group, Meter, Sums, Term};
use crate::load::{load, Loaded, Metal, Names};
use crate::log::{Entry, Fnv, Trace, What};
use crate::meter::{MeterError, MeterReading, MeterSpec, Running, Slice, Stay};
use crate::{
    Core, Diagnostic, Fault, Level, LoadError, Netlist, Raised, Severity, TraceMode, ViewValue,
    Work,
};
use eon_prova_analog::Held;
use eon_prova_time::{Clock, Freq, SimTime, Span};
use std::collections::{BTreeMap, VecDeque};

/// Views close this often per simulated second. A constant, because closed views are in the trace.
const CLOSINGS: Freq = match Freq::hz(60) {
    Some(freq) => freq,
    None => unreachable!(),
};

/// The log is emptied when a group has written its share of this many entries.
const LOG_ENTRIES: usize = 1 << 16;
const LEAST_SHARE: usize = 16;

const TICK: Span = Span::from_ps(1);

/// The number of a part: parts are sorted by the bytes of their ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartIx(pub u32);

/// The number of a net: pins that are one piece of metal have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NetIx(pub u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetReading {
    /// Above the common reference. In a net that nothing holds only the differences to the nets that
    /// elements join to it mean something.
    pub volts: f64,
    pub held: Held,
}

/// The current through an element from its `a` to its `b`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElementReading {
    pub amps: f64,
    /// The sum of the current over the time from the start until `at`. The difference of two readings
    /// divided by the time between them is the exact mean current: the light of an LED on PWM.
    pub amp_seconds: f64,
    pub at: SimTime,
}

/// What a circuit may cost. A hostile one is refused or stopped, never followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub parts: usize,
    /// Of all parts together. Never more than 65 535.
    pub pins: usize,
    pub wires: usize,
    pub cores: usize,
    /// Of all parts together. Never more than 65 535.
    pub elements: usize,
    /// Of one island: its nets, one more for each junction, and one for each small resistance or source.
    pub unknowns: usize,
    /// Changes of pins that the chips of a group have announced and that are still to come.
    pub planned_changes: usize,
    pub probes: usize,
    /// Of one probe. The last ones are kept.
    pub probe_points: usize,
    /// Of one serial port. The last ones are kept.
    pub serial_bytes: usize,
    /// The same for the bytes with their times, which are far larger.
    pub serial_times: usize,
    /// Of [`TraceMode::Keep`]. The first ones are kept; the hash has them all.
    pub trace_lines: usize,
    /// Each has its sums of a hundred slices, about 6 kB, once its window is over.
    pub meters: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            parts: 4_096,
            pins: 65_535,
            wires: 65_536,
            cores: 64,
            elements: 16_384,
            unknowns: 1_000,
            planned_changes: 1_000_000,
            probes: 64,
            probe_points: 1_000_000,
            serial_bytes: 1 << 20,
            serial_times: 1 << 16,
            trace_lines: 1_000_000,
            meters: 4_096,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub limits: Limits,
    pub trace: TraceMode,
    /// Runs everything as if it could influence everything. Slower, and the trace is the same.
    pub one_group: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Reached,
    /// The work is spent. Everything up to this instant is done; the next call goes on from there. At
    /// the very start it is 0, and then not even the first instant is done.
    Budget(SimTime),
    /// A chip has stopped at a breakpoint. Everything up to this instant is done.
    Paused(SimTime),
    /// It cannot go on. Everything before this instant is done.
    Failed(SimTime, Fault),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlValue {
    /// The control stays there until the next one.
    Number(f64),
    /// The part sees them once ([`crate::Ctx::bytes`]). Several for one instant are put together.
    Bytes(Vec<u8>),
}

/// Something from outside: a person has moved a control, or typed into a serial monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct InputEvent {
    pub at: SimTime,
    pub part: PartIx,
    pub control: u8,
    pub value: ControlValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputError {
    /// No such part, or it has no such control.
    UnknownControl,
    /// Something at this instant or later is already done.
    TooLate,
    /// Not a finite number.
    Number,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeError {
    /// No such pin, or it belongs to a part that is only metal and reads nothing.
    UnknownPin,
    TooMany,
}

/// The number of a view closing; 0 before the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameMark(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeId(usize);

/// A pin reads another level from `at` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub at: SimTime,
    pub level: Level,
}

/// A byte that a part has given out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialByte {
    /// When it began to arrive at the part ([`crate::Ctx::serial_since`]).
    pub began: SimTime,
    /// When the part had it.
    pub at: SimTime,
    pub byte: u8,
}

/// The last items of a list, each known by its position in the whole list.
#[derive(Clone, Debug)]
struct Tail<T> {
    items: VecDeque<T>,
    most: usize,
    /// The position of the item that comes next.
    end: u64,
}

impl<T: Copy> Tail<T> {
    fn new(most: usize) -> Tail<T> {
        Tail {
            items: VecDeque::new(),
            most,
            end: 0,
        }
    }

    fn push(&mut self, item: T) {
        self.end += 1;
        self.items.push_back(item);
        if self.items.len() > self.most {
            self.items.pop_front();
        }
    }

    fn since(&self, since: u64, out: &mut Vec<T>) -> u64 {
        let start = self.end - self.items.len() as u64;
        let skip = since.saturating_sub(start).min(self.items.len() as u64);
        out.extend(self.items.range(skip as usize..));
        self.end
    }
}

#[derive(Clone)]
struct Port {
    bytes: Tail<u8>,
    times: Tail<SerialByte>,
}

#[derive(Clone)]
struct Probe {
    part: u32,
    pin: u16,
    /// Edges up to here belong to the time before the probe.
    after: SimTime,
    edges: Tail<Edge>,
}

/// A meter at a fixed voltage that looks at several groups, which run one after the other: each tells its
/// share when it changes.
#[derive(Clone)]
struct Shared {
    volts: f64,
    held: Held,
    shares: Vec<f64>,
    running: Running,
}

/// What the shares are together.
fn together(volts: f64, shares: &[f64]) -> Stay {
    let amps = shares.iter().fold(0.0, |sum, share| sum + share);
    let gives = volts * amps;
    Stay { volts, amps, gives }
}

/// Where a meter is.
#[derive(Clone, Copy)]
enum MeterPlace {
    Group(u32, u32),
    Shared(u32),
}

/// Part, code, pins, and the pin of another part.
type Cause = (u32, &'static str, Vec<u16>, Option<(PartIx, u16)>);

/// A circuit while it is simulated. Plain data: [`Kernel::try_clone`] gives a second one that goes on in
/// the same way, and a host may move it to another thread.
pub struct Kernel {
    cores: Vec<Box<dyn Core>>,
    state: State,
}

#[derive(Clone)]
struct State {
    names: Names,
    metal: Metal,
    /// The group and the number in it, of the nets that are not only metal.
    nets: BTreeMap<u32, (u32, u32)>,
    /// The group and the number in it, of the parts that are not only metal.
    places: Vec<Option<(u32, u32)>>,
    groups: Vec<Group>,
    /// Everything before this instant is done and in the lists below.
    front: SimTime,
    failed: Option<(SimTime, Fault)>,
    closings: Clock,
    closed: u64,
    limits: Limits,
    trace: Trace,
    raised: Vec<Raised>,
    /// Where in `raised` a cause is.
    causes: BTreeMap<Cause, usize>,
    serial: BTreeMap<(u32, u8), Port>,
    probes: Vec<Probe>,
    views: BTreeMap<(u32, u8), (u64, ViewValue)>,
    recording: Vec<InputEvent>,
    /// Entries that are not from a group.
    log: Vec<Entry>,
    meters: Vec<MeterPlace>,
    shared: Vec<Shared>,
}

impl Kernel {
    pub fn new(netlist: Netlist, options: &Options) -> Result<Kernel, LoadError> {
        let limits = &options.limits;
        let Loaded {
            names,
            metal,
            mut groups,
            cores,
            not_powered,
            parts,
        } = load(netlist, limits, options.one_group)?;
        let mut places = vec![None; parts];
        let mut nets = BTreeMap::new();
        for (number, group) in groups.iter_mut().enumerate() {
            for (local, part) in group.parts.iter().enumerate() {
                places[part.ix as usize] = Some((number as u32, local as u32));
                for pin in 0..part.pins {
                    let local = group.pins[part.first_pin as usize + usize::from(pin)].net;
                    if let (Some((_, net)), Some(local)) = (metal.net_of(part.ix, pin), local) {
                        nets.insert(net, (number as u32, local));
                    }
                }
            }
            for pin in &mut group.pins {
                pin.watched = options.trace != TraceMode::Off;
            }
        }
        let not_powered = not_powered.into_iter().map(|(part, pin)| Entry {
            at: SimTime::ZERO,
            part,
            what: What::Diagnostic(Diagnostic {
                code: Diagnostic::NOT_POWERED,
                severity: Severity::Warning,
                pins: vec![pin],
                other: None,
                values: Vec::new(),
            }),
        });
        let state = State {
            log: not_powered.collect(),
            names,
            metal,
            nets,
            places,
            groups,
            front: SimTime::ZERO,
            failed: None,
            closings: Clock::new(SimTime::ZERO, CLOSINGS),
            closed: 0,
            trace: Trace {
                mode: options.trace,
                hash: Fnv::default(),
                lines: Vec::new(),
                most_lines: limits.trace_lines,
            },
            limits: limits.clone(),
            raised: Vec::new(),
            causes: BTreeMap::new(),
            serial: BTreeMap::new(),
            probes: Vec::new(),
            views: BTreeMap::new(),
            recording: Vec::new(),
            meters: Vec::new(),
            shared: Vec::new(),
        };
        Ok(Kernel { cores, state })
    }

    /// Simulates everything up to and including `end`, or until the work is spent. Where it is cut never
    /// changes a result.
    pub fn run_until(&mut self, end: SimTime, mut work: Work) -> RunStatus {
        let Kernel { cores, state } = self;
        // Things at NEVER do not happen.
        let end = end.min(SimTime::from_ps(u64::MAX - 1));
        let share = (LOG_ENTRIES / state.groups.len().max(1)).max(LEAST_SHARE);
        loop {
            if let Some((at, fault)) = state.failed {
                return RunStatus::Failed(at, fault);
            }
            if state.front > end {
                return RunStatus::Reached;
            }
            if work.is_empty() {
                return RunStatus::Budget(state.done());
            }
            let closing = state.closings.at(state.closed + 1);
            let target = closing.min(end);
            let mut paused = false;
            for group in &mut state.groups {
                let cores = &mut cores[group.cores.clone()];
                paused = group.advance(cores, target, &mut work, share);
                if paused {
                    break;
                }
            }
            let fronts = state.groups.iter().map(Group::front);
            state.front = fronts.fold(target.after(TICK), SimTime::min);
            if state.front > closing {
                let looked_at = state.groups.iter().map(Group::closing_work);
                work.take(1 + looked_at.sum::<u64>());
                state.close(closing);
            }
            state.commit();
            state.failed = state.fault();
            if paused && state.failed.is_none() {
                return RunStatus::Paused(state.done());
            }
        }
    }

    /// A control changes now: right after everything that is already done. The answer is that instant.
    pub fn input(
        &mut self,
        part: PartIx,
        control: u8,
        value: ControlValue,
    ) -> Result<SimTime, InputError> {
        let last = self.state.groups.iter().map(|g| g.last).max();
        let at = last.unwrap_or(SimTime::ZERO).after(TICK);
        let event = InputEvent {
            at,
            part,
            control,
            value,
        };
        self.input_at(event).map(|()| at)
    }

    /// The same for a known instant, which has to be in the future: this replays a recording.
    pub fn input_at(&mut self, event: InputEvent) -> Result<(), InputError> {
        let state = &mut self.state;
        let place = state.places.get(event.part.0 as usize).copied().flatten();
        let (group, part) = place.ok_or(InputError::UnknownControl)?;
        let group = &mut state.groups[group as usize];
        if usize::from(event.control) >= group.parts[part as usize].controls.len() {
            return Err(InputError::UnknownControl);
        }
        if matches!(event.value, ControlValue::Number(n) if !n.is_finite()) {
            return Err(InputError::Number);
        }
        if event.at <= group.last || event.at < state.front {
            return Err(InputError::TooLate);
        }
        group.input(event.at, part, event.control, event.value.clone());
        state.recording.push(event);
        Ok(())
    }

    /// Everything that came from outside. With the circuit it is a full replay.
    pub fn recording(&self) -> &[InputEvent] {
        &self.state.recording
    }

    /// Appends the latest value of every view that has changed in a closing after `since`: part (u32),
    /// view, kind (0 level, 1 number), length (u32), bytes; little endian. The answer is the mark for the
    /// next call.
    pub fn frame(&self, since: FrameMark, out: &mut Vec<u8>) -> FrameMark {
        for (&(part, view), &(closing, value)) in &self.state.views {
            if closing > since.0 {
                let (kind, bytes, length) = value.encode();
                out.extend(part.to_le_bytes());
                out.extend([view, kind]);
                out.extend((length as u32).to_le_bytes());
                out.extend(&bytes[..length]);
            }
        }
        FrameMark(self.state.closed)
    }

    /// From now on the last `depth` level changes of a pin are kept. It changes nothing in the circuit.
    pub fn probe(&mut self, part: PartIx, pin: u16, depth: usize) -> Result<ProbeId, ProbeError> {
        let state = &mut self.state;
        let place = state.places.get(part.0 as usize).copied().flatten();
        let (group, local) = place.ok_or(ProbeError::UnknownPin)?;
        let group = &mut state.groups[group as usize];
        let of_part = &group.parts[local as usize];
        if pin >= of_part.pins {
            return Err(ProbeError::UnknownPin);
        }
        if state.probes.len() >= state.limits.probes {
            return Err(ProbeError::TooMany);
        }
        group.pins[of_part.first_pin as usize + usize::from(pin)].watched = true;
        state.probes.push(Probe {
            part: part.0,
            pin,
            after: group.last,
            edges: Tail::new(depth.min(state.limits.probe_points)),
        });
        Ok(ProbeId(state.probes.len() - 1))
    }

    /// Appends the level changes of a probe from position `since` on and returns the position after them.
    /// If more have passed than were appended, the oldest are lost.
    pub fn edges(&self, probe: ProbeId, since: u64, out: &mut Vec<Edge>) -> u64 {
        let probe = self.state.probes.get(probe.0);
        probe.map_or(0, |p| p.edges.since(since, out))
    }

    /// The same for the bytes that a part has given out with [`crate::Ctx::serial`].
    pub fn serial(&self, part: PartIx, number: u8, since: u64, out: &mut Vec<u8>) -> u64 {
        let sent = self.state.serial.get(&(part.0, number));
        sent.map_or(0, |p| p.bytes.since(since, out))
    }

    /// The same with the times. The positions are those of [`Kernel::serial`].
    pub fn serial_times(
        &self,
        part: PartIx,
        number: u8,
        since: u64,
        out: &mut Vec<SerialByte>,
    ) -> u64 {
        let sent = self.state.serial.get(&(part.0, number));
        sent.map_or(0, |p| p.times.since(since, out))
    }

    /// The net of a pin of any part, also of one that is only metal.
    pub fn net(&self, part: PartIx, pin: u16) -> Option<NetIx> {
        self.state.metal.net_of(part.0, pin).map(|(_, n)| NetIx(n))
    }

    /// The voltage of a net as it stands. Reading changes nothing, here and in the functions below.
    pub fn net_volts(&self, net: NetIx) -> NetReading {
        let state = &self.state;
        let (volts, held) = match (state.metal.fixed.get(&net.0), state.nets.get(&net.0)) {
            (Some(&volts), _) => (volts, Held::Firmly),
            (_, Some(&(group, net))) => state.groups[group as usize].net_volts(net),
            _ => (0.0, Held::Not),
        };
        NetReading { volts, held }
    }

    /// The current that flows out of a part through this pin into its net, in amperes. Over all pins of a
    /// net it adds up to 0, so on the way through wires it follows from the pins on one side of a wire.
    /// Metal only passes current on: 0. A pin that holds the net at its voltage gives what the others take;
    /// several of them on one net share it in a way that ideal supplies do not know: `None`, as for a pin
    /// that is not there. A supply or ground pin of a part has the current of the part's drives, not what
    /// the part itself uses.
    pub fn pin_amps(&self, part: PartIx, pin: u16) -> Option<f64> {
        let state = &self.state;
        let (number, net) = state.metal.net_of(part.0, pin)?;
        let own = |part: u32, pin: u16| {
            let place = state.places.get(part as usize).copied().flatten();
            place.map_or(0.0, |(g, p)| state.groups[g as usize].pin_amps(p, pin))
        };
        let rails = state.metal.rails.get(&net);
        let Some(rails) = rails.filter(|rails| rails.contains(&number)) else {
            return Some(own(part.0, pin));
        };
        if rails.len() > 1 {
            return None;
        }
        let parts = state.groups.iter().flat_map(|g| &g.parts);
        let pins = parts.flat_map(|p| (0..p.pins).map(|pin| (p.ix, pin)));
        let others = |&(p, pin): &(u32, u16)| {
            let place = state.metal.net_of(p, pin);
            place.is_some_and(|(n, on)| on == net && n != number)
        };
        let here = pins.filter(others);
        Some(0.0 - here.map(|(p, pin)| own(p, pin)).sum::<f64>())
    }

    /// What flows through an element of a part.
    pub fn element(&self, part: PartIx, element: u16) -> Option<ElementReading> {
        let state = &self.state;
        let (group, local) = state.places.get(part.0 as usize).copied().flatten()?;
        let group = &state.groups[group as usize];
        let of = &group.parts[local as usize];
        if element >= of.elements {
            return None;
        }
        let e = &group.elements[(of.first_element + u32::from(element)) as usize];
        let island = &group.islands[e.island as usize];
        // When the work was spent some groups are ahead of others.
        let at = state.done().max(island.since());
        Some(ElementReading {
            amps: island.amps(e.number),
            amp_seconds: island.flowed(e.number, at) / 1e12,
            at,
        })
    }

    /// The window of a meter: a shorter one would cost as much as the circuit, and a longer one would only
    /// say what the total says.
    pub const LEAST_WINDOW: Span = Span::from_ms(100);
    pub const MOST_WINDOW: Span = Span::from_secs(1_000);

    /// From now on these meters add up what flows, and those of before are gone. They change nothing in the
    /// circuit nor in the trace, and cost time and memory only while there are some; an empty list ends it.
    ///
    /// The figures of the window are those of its last hundred equal slices that are over.
    pub fn start_meters(&mut self, specs: &[MeterSpec], window: Span) -> Result<(), MeterError> {
        let state = &mut self.state;
        if !(Kernel::LEAST_WINDOW..=Kernel::MOST_WINDOW).contains(&window) {
            return Err(MeterError::Window);
        }
        let limit = state.limits.meters;
        if specs.len() > limit {
            return Err(MeterError::TooMany { limit });
        }
        // Some groups may be ahead of others. Before this instant every one of them only says what it was.
        let done = state.groups.iter().map(|g| g.last).max();
        let mark = done.unwrap_or(SimTime::ZERO).max(state.done());
        let mut lists: Vec<Vec<Meter>> = vec![Vec::new(); state.groups.len()];
        let (mut places, mut all_shared) = (Vec::new(), Vec::new());
        for (number, spec) in specs.iter().enumerate() {
            let found = state.meter_of(spec);
            let (volts, held, mut meters) = found.ok_or(MeterError::Unknown(number))?;
            if meters.len() == 1 {
                if let Some((number, mut meter)) = meters.pop_first() {
                    let stay = state.groups[number as usize].stay(&meter);
                    meter.sums = Sums::Here(Box::new(Running::new(mark, window, stay)));
                    let list = &mut lists[number as usize];
                    places.push(MeterPlace::Group(number, list.len() as u32));
                    list.push(meter);
                }
                continue;
            }
            // Its voltage never changes: a net that is not fixed is in one group.
            let mut shares = Vec::with_capacity(meters.len());
            for (place, (number, mut meter)) in (0..).zip(meters) {
                let amps = state.groups[number as usize].stay(&meter).amps;
                shares.push(amps);
                let meter_number = all_shared.len() as u32;
                meter.sums = Sums::Share {
                    meter: meter_number,
                    place,
                    amps,
                };
                lists[number as usize].push(meter);
            }
            let running = Running::new(mark, window, together(volts, &shares));
            places.push(MeterPlace::Shared(all_shared.len() as u32));
            all_shared.push(Shared {
                volts,
                held,
                shares,
                running,
            });
        }
        state.log.retain(|e| !matches!(e.what, What::Flow { .. }));
        for (group, list) in state.groups.iter_mut().zip(lists) {
            group.start_meters(list);
        }
        (state.meters, state.shared) = (places, all_shared);
        Ok(())
    }

    /// The meters add up nothing any more, and there are none.
    pub fn stop_meters(&mut self) {
        // An empty list with a right window is never refused.
        let _ = self.start_meters(&[], Kernel::MOST_WINDOW);
    }

    /// Meter `number` of the list that was given to [`Kernel::start_meters`].
    pub fn meter(&self, number: usize) -> Option<MeterReading> {
        let (running, held) = self.state.running(number)?;
        Some(running.read(self.state.done().max(running.since()), held))
    }

    /// Appends the current of a meter over the window: its slices that are over, and the one that is not.
    pub fn curve(&self, number: usize, out: &mut Vec<Slice>) {
        if let Some((running, _)) = self.state.running(number) {
            running.curve(self.state.done().max(running.since()), out);
        }
    }

    /// How many elements a part has, and whether something in it drives its pins. `None`: only metal, or no
    /// such part.
    pub fn inside(&self, part: PartIx) -> Option<(u16, bool)> {
        let (group, local) = self.state.places.get(part.0 as usize).copied().flatten()?;
        let group = &self.state.groups[group as usize];
        let part = &group.parts[local as usize];
        let pins = &group.pins[part.first_pin as usize..][..usize::from(part.pins)];
        Some((part.elements, pins.iter().any(|pin| pin.drives)))
    }

    /// The two pins of an element of a part, its `a` first.
    pub fn ends(&self, part: PartIx, element: u16) -> Option<[u16; 2]> {
        let (group, local) = self.state.places.get(part.0 as usize).copied().flatten()?;
        let group = &self.state.groups[group as usize];
        let of = &group.parts[local as usize];
        let e = &group.elements[(of.first_element + u32::from(element)) as usize..];
        (element < of.elements)
            .then(|| e.first().map(|e| [e.a, e.b]))
            .flatten()
    }

    /// Whether this pin holds its net at a voltage ([`crate::PinRole::Rail`]).
    pub fn holds(&self, part: PartIx, pin: u16) -> bool {
        let metal = &self.state.metal;
        let place = metal.net_of(part.0, pin);
        let rails = place.and_then(|(number, net)| Some((number, metal.rails.get(&net)?)));
        rails.is_some_and(|(number, rails)| rails.contains(&number))
    }

    /// The name of a pin of a part.
    pub fn pin_name(&self, part: PartIx, pin: u16) -> &str {
        self.state.names.pin(part.0, pin)
    }

    /// The parts that elements join directly or through others to an element of this one, itself included.
    pub fn around(&self, part: PartIx) -> Vec<PartIx> {
        let place = self.state.places.get(part.0 as usize).copied().flatten();
        let Some((group, local)) = place else {
            return Vec::new();
        };
        let group = &self.state.groups[group as usize];
        let islands = 0..group.islands.len() as u32;
        let part = group.parts[local as usize].ix;
        let mut around: Vec<PartIx> = islands
            .map(|island| group.parts_of(island))
            .filter(|parts| parts.contains(&part))
            .flatten()
            .map(PartIx)
            .collect();
        around.sort_unstable();
        around.dedup();
        around
    }

    /// In the order of their first times. The list only grows, but the counts in it change.
    pub fn diagnostics(&self) -> &[Raised] {
        &self.state.raised
    }

    /// Equal for equal behaviour, whatever the slices, budgets, readers and the order in the netlist.
    pub fn trace_hash(&self) -> u64 {
        self.state.trace.hash.0
    }

    /// One line for each entry, with [`TraceMode::Keep`].
    pub fn trace(&self) -> &[String] {
        &self.state.trace.lines
    }

    pub fn part(&self, id: &str) -> Option<PartIx> {
        self.state.names.find_part(id).map(PartIx)
    }

    pub fn id_of(&self, part: PartIx) -> &str {
        self.state.names.part(part.0)
    }

    pub fn pin(&self, part: PartIx, name: &str) -> Option<u16> {
        self.state.names.find_pin(part.0, name)
    }

    /// All parts, by the bytes of their ids.
    pub fn parts(&self) -> impl Iterator<Item = PartIx> {
        (0..self.state.places.len() as u32).map(PartIx)
    }

    /// How many groups there are that cannot influence each other.
    pub fn groups(&self) -> usize {
        self.state.groups.len()
    }

    /// A second simulation in the same state; `None` if a chip cannot be copied.
    pub fn try_clone(&self) -> Option<Kernel> {
        Some(Kernel {
            cores: self
                .cores
                .iter()
                .map(|c| c.boxed_clone())
                .collect::<Option<_>>()?,
            state: self.state.clone(),
        })
    }
}

impl State {
    /// The last instant up to which everything is done.
    fn done(&self) -> SimTime {
        SimTime::from_ps(self.front.ps().saturating_sub(1))
    }

    /// A chip or an island that has failed holds its group at that time. When all others have come that far
    /// the simulation ends there, so it does not matter which group ran first.
    fn fault(&self) -> Option<(SimTime, Fault)> {
        let chips = self.groups.iter().flat_map(|g| &g.chips);
        let chips = chips.filter_map(|c| Some((c.next, c.fault?)));
        let islands = self.groups.iter().filter_map(|g| g.failed);
        let now = chips.chain(islands).filter(|f| f.0 == self.front);
        now.reduce(|a, b| (a.0, a.1.min_part(b.1)))
    }

    /// What a meter adds up, for each group with something of it. The voltage is for a meter of none or
    /// several groups.
    #[allow(clippy::type_complexity, reason = "used once")]
    fn meter_of(&self, spec: &MeterSpec) -> Option<(f64, Held, BTreeMap<u32, Meter>)> {
        let place = |part: PartIx| self.places.get(part.0 as usize).copied().flatten();
        let new = |ends, takes| Meter {
            ends,
            terms: Vec::new(),
            takes,
            touched: false,
            // Until it is known whether it is alone.
            sums: Sums::Share {
                meter: 0,
                place: 0,
                amps: 0.0,
            },
        };
        let mut meters = BTreeMap::new();
        let (net, pins, into) = match spec {
            &MeterSpec::Element(part, element) => {
                let (number, local) = place(part)?;
                let group = &self.groups[number as usize];
                let of = &group.parts[local as usize];
                if element >= of.elements {
                    return None;
                }
                let e = of.first_element + u32::from(element);
                let wired = &group.elements[e as usize];
                let ends = [wired.a, wired.b].map(|pin| {
                    let pin = &group.pins[(of.first_pin + u32::from(pin)) as usize];
                    pin.net.map_or(End::Fixed(pin.seen), End::Net)
                });
                let mut meter = new(ends, true);
                let of = Flow::Element(e);
                meter.terms.push(Term { of, minus: false });
                meters.insert(number, meter);
                return Some((0.0, Held::Not, meters));
            }
            MeterSpec::Pins { net, pins, into } => (net.0, pins, *into),
        };
        let fixed = self.metal.fixed.get(&net).copied();
        let (volts, held) = fixed.map_or((0.0, Held::Not), |volts| (volts, Held::Firmly));
        let mut end = End::Fixed(volts);
        let of_net = self.nets.get(&net).filter(|_| fixed.is_none());
        if let Some(&(group, local)) = of_net {
            end = End::Net(local);
            meters.insert(group, new([end, End::Fixed(0.0)], false));
        }
        for &(part, pin) in pins {
            let (own, on) = self.metal.net_of(part.0, pin)?;
            if on != net {
                return None;
            }
            if self.metal.rails.get(&net).is_some_and(|r| r.contains(&own)) {
                continue;
            }
            // Metal only passes current on. On a net that is not fixed, a part of another group has a supply
            // pin that nothing drives: it is off.
            let here =
                |place: &(u32, u32)| fixed.is_some() || of_net.is_some_and(|n| n.0 == place.0);
            if let Some((number, local)) = place(part).filter(here) {
                let meter = meters.entry(number);
                let meter = meter.or_insert_with(|| new([end, End::Fixed(0.0)], false));
                let group = &self.groups[number as usize];
                group.terms(local, pin, into, &mut meter.terms);
            }
        }
        Some((volts, held, meters))
    }

    fn running(&self, number: usize) -> Option<(&Running, Held)> {
        match *self.meters.get(number)? {
            MeterPlace::Shared(number) => {
                let shared = &self.shared[number as usize];
                Some((&shared.running, shared.held))
            }
            MeterPlace::Group(group, number) => {
                let group = &self.groups[group as usize];
                let meter = group.meters.as_ref()?.list.get(number as usize)?;
                let held = meter.ends.map(|end| match end {
                    End::Fixed(_) => Held::Firmly,
                    End::Net(net) => group.net_volts(net).1,
                });
                let held = match held {
                    [Held::Not, _] | [_, Held::Not] => Held::Not,
                    [Held::Barely, _] | [_, Held::Barely] => Held::Barely,
                    _ => Held::Firmly,
                };
                match &meter.sums {
                    Sums::Here(running) => Some((running, held)),
                    Sums::Share { .. } => None,
                }
            }
        }
    }

    fn close(&mut self, at: SimTime) {
        self.closed += 1;
        let State {
            views, log, closed, ..
        } = self;
        for group in &mut self.groups {
            group.close(at, |part, view, value| {
                let old = views.insert((part, view), (*closed, value));
                match old {
                    // Bits, not numbers: NaN is a value like any other here.
                    Some((k, old)) if old.encode() == value.encode() => {
                        views.insert((part, view), (k, old));
                    }
                    _ => log.push(Entry {
                        at,
                        part,
                        what: What::View { view, value },
                    }),
                }
            });
        }
    }

    /// Takes over what the groups have logged before `front`, in the canonical order.
    fn commit(&mut self) {
        let front = self.front;
        let mut log = std::mem::take(&mut self.log);
        for group in &mut self.groups {
            if group.log.is_empty() {
                continue;
            }
            group.log.sort_by_key(Entry::key);
            let done = group.log.partition_point(|e| e.at < front);
            log.extend(group.log.drain(..done));
        }
        log.sort_by_key(Entry::key);
        let done = log.partition_point(|e| e.at < front);
        for entry in log.drain(..done) {
            self.take_over(&entry);
        }
        self.log = log;
    }

    fn take_over(&mut self, entry: &Entry) {
        let &Entry { at, part, .. } = entry;
        match &entry.what {
            &What::Level { pin, level } => {
                self.trace.add(entry, &self.names);
                for probe in &mut self.probes {
                    if (probe.part, probe.pin) == (part, pin) && at > probe.after {
                        probe.edges.push(Edge { at, level });
                    }
                }
            }
            &What::Serial { port, byte, began } => {
                self.trace.add(entry, &self.names);
                let limits = &self.limits;
                let port = self.serial.entry((part, port)).or_insert_with(|| Port {
                    bytes: Tail::new(limits.serial_bytes),
                    times: Tail::new(limits.serial_times),
                });
                port.bytes.push(byte);
                port.times.push(SerialByte { began, at, byte });
            }
            What::View { .. } => self.trace.add(entry, &self.names),
            &What::Flow { meter, place, amps } => {
                let shared = self.shared.get_mut(meter as usize);
                if let Some((shared, place)) = shared.map(|s| (s, place as usize)) {
                    if let Some(share) = shared.shares.get_mut(place) {
                        *share = amps;
                        let stay = together(shared.volts, &shared.shares);
                        shared.running.change(at, stay);
                    }
                }
            }
            What::Diagnostic(what) => {
                let cause = (part, what.code, what.pins.clone(), what.other);
                if let Some(raised) = self
                    .causes
                    .get(&cause)
                    .and_then(|&i| self.raised.get_mut(i))
                {
                    raised.count += 1;
                    return;
                }
                self.trace.add(entry, &self.names);
                self.causes.insert(cause, self.raised.len());
                self.raised.push(Raised {
                    what: what.clone(),
                    part: PartIx(part),
                    at,
                    count: 1,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Behaviour, Causes, Conductor, Ctx, Delay, Drive, ElementSpec, PartSpec, PinRole};
    use crate::{Junction, PinRef, PinSpec};

    /// Gives out a hundred bytes every microsecond.
    #[derive(Clone)]
    struct Chatter;

    impl Behaviour for Chatter {
        fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
            (0..100).for_each(|byte| ctx.serial(0, byte));
            ctx.wake(0, Delay::new(Span::from_us(1)));
        }

        fn boxed_clone(&self) -> Box<dyn Behaviour> {
            Box::new(Chatter)
        }
    }

    /// Gives out one byte for each time it wakes, which began when it woke the last time.
    #[derive(Clone)]
    struct Slow {
        began: SimTime,
        next: u8,
    }

    impl Behaviour for Slow {
        fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
            if why.timer(0) {
                ctx.serial_since(self.began, 3, self.next);
                self.next += 1;
            }
            self.began = ctx.now();
            ctx.wake(0, Delay::new(Span::from_us(10)));
        }

        fn boxed_clone(&self) -> Box<dyn Behaviour> {
            Box::new(self.clone())
        }
    }

    #[test]
    fn a_serial_byte_has_the_time_of_its_start_and_of_its_end() {
        let slow = Slow {
            began: SimTime::ZERO,
            next: 7,
        };
        let netlist = Netlist {
            parts: vec![PartSpec::behaviour("slow", Vec::new(), Box::new(slow))],
            ..Netlist::default()
        };
        let mut kernel = Kernel::new(netlist, &Options::default()).unwrap();
        let us = |n| SimTime::ZERO.after(Span::from_us(n));
        kernel.run_until(us(35), Work::new(u64::MAX));
        let byte = |n: u8| SerialByte {
            began: us(u64::from(n) * 10),
            at: us(u64::from(n) * 10 + 10),
            byte: 7 + n,
        };
        let mut bytes = Vec::new();
        assert_eq!(kernel.serial_times(PartIx(0), 3, 1, &mut bytes), 3);
        assert_eq!(bytes, [byte(1), byte(2)]);
    }

    /// Between two closings lie 16 ms, in which a circuit can write millions of entries. They are only
    /// in order when all groups have come as far, and must not pile up until then.
    #[test]
    fn the_log_stays_small_however_much_happens() {
        let part = |id| PartSpec::behaviour(id, Vec::new(), Box::new(Chatter));
        let netlist = Netlist {
            parts: vec![part("a"), part("b")],
            ..Netlist::default()
        };
        let mut kernel = Kernel::new(netlist, &Options::default()).unwrap();
        let end = SimTime::ZERO.after(Span::from_ms(15));
        assert_eq!(
            kernel.run_until(end, Work::new(u64::MAX)),
            RunStatus::Reached
        );
        let mut bytes = Vec::new();
        assert_eq!(kernel.serial(PartIx(1), 0, 0, &mut bytes), 15_001 * 100);
        assert_eq!(bytes.len(), 1 << 20);
        let mut times = Vec::new();
        assert_eq!(
            kernel.serial_times(PartIx(1), 0, 0, &mut times),
            15_001 * 100
        );
        assert_eq!(times.len(), 1 << 16);
        assert_eq!(times.last().map(|t| (t.at, t.byte)), Some((end, 99)));
        let sizes = kernel.state.groups.iter().map(|g| g.log.capacity());
        // A Vec doubles when it grows.
        assert!(sizes.max() <= Some(2 * (LOG_ENTRIES / 2 + 100)));
        assert!(kernel.state.log.capacity() <= 2 * (LOG_ENTRIES + 200));
    }

    /// Its pin is high and low for half a second each.
    #[derive(Clone)]
    struct Blink {
        high: bool,
    }

    impl Behaviour for Blink {
        fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
            self.high = !self.high;
            let drive = if self.high {
                Drive::high(0.04)
            } else {
                Drive::low(0.04)
            };
            ctx.drive(0, drive, Delay::MIN);
            ctx.wake(0, Delay::new(Span::from_ms(500)));
        }

        fn boxed_clone(&self) -> Box<dyn Behaviour> {
            Box::new(self.clone())
        }
    }

    /// Six changes in three seconds, and two solves for them: the others are remembered. One more is that of
    /// the first instant, in which nothing drives the pin yet.
    #[test]
    fn a_blinking_led_solves_its_island_twice() {
        let pin = |name: &str, role| PinSpec {
            name: name.into(),
            role,
            sense: None,
        };
        let pins = vec![
            pin("out", PinRole::Io),
            pin("VCC", PinRole::Supply),
            pin("GND", PinRole::Ground),
        ];
        let blink = PartSpec::behaviour("blink", pins, Box::new(Blink { high: false }));
        let supply = vec![
            pin("5V", PinRole::Rail(5.0)),
            pin("GND", PinRole::Rail(0.0)),
        ];
        let led = ElementSpec {
            a: 0,
            b: 1,
            what: Conductor::Junction(Junction {
                saturation: 1e-20,
                emission: 1.8,
                ohms: 220.0,
                breakdown: None,
            }),
            most_amps: None,
            most_reverse: None,
        };
        let ends = vec![pin("a", PinRole::Io), pin("c", PinRole::Io)];
        let wire =
            |a: (&str, &str), b: (&str, &str)| (PinRef::new(a.0, a.1), PinRef::new(b.0, b.1));
        let netlist = Netlist {
            parts: vec![
                blink,
                PartSpec::metal("supply", supply, Vec::new()),
                PartSpec::metal("led", ends, Vec::new()).elements(vec![led]),
            ],
            wires: vec![
                wire(("blink", "VCC"), ("supply", "5V")),
                wire(("blink", "GND"), ("supply", "GND")),
                wire(("blink", "out"), ("led", "a")),
                wire(("led", "c"), ("supply", "GND")),
            ],
            ..Netlist::default()
        };
        let mut kernel = Kernel::new(netlist, &Options::default()).unwrap();
        // No state is forgotten with so few, so each that was solved is still there.
        let mut solved = |end: SimTime| {
            let status = kernel.run_until(end, Work::new(u64::MAX));
            assert_eq!(status, RunStatus::Reached);
            kernel.state.groups[0].islands[0].states()
        };
        assert_eq!(solved(SimTime::ZERO), 1);
        assert_eq!(solved(SimTime::ZERO.after(Span::from_ms(3_000))), 1 + 2);
    }
}
