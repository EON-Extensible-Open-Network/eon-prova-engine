// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Chips, parts and nets that can influence each other, and the loop that runs them
//! (docs/architecture.md, sections 1.2, 4.2 and 7).

use crate::diagnostic::{Contract, Fault};
use crate::island::{input_from, ElementSpec, Heat, Island, Settled, Sum};
use crate::log::{Entry, What};
use crate::meter::{Running, Stay};
use crate::net::{solve, Branch, Rails, Thresholds};
use crate::part::MAX_TIMERS;
use crate::queue::Queue;
use crate::{
    Behaviour, Causes, ControlValue, Core, CoreOutput, Ctx, Diagnostic, Drive, Level, PartIx,
    PinIx, Severity, Stop, ViewWriter, Work,
};
use eon_prova_analog::{Element, Held};
use eon_prova_time::{SimTime, Span};
use std::collections::{BTreeMap, VecDeque};
use std::mem::take;
use std::ops::Range;

/// A part that reacts more than 10^7 times per simulated second is reported. It is counted in windows of
/// this length: a shorter one would report a burst on an SPI clock, a longer one would come minutes late.
const WINDOW: Span = Span::from_ms(10);
const MOST_REACTIONS: u32 = 100_000;
/// A weaker path than this holds a net barely, as in the solver.
const LEAST_FIRM: f64 = 1e-10;

#[derive(Clone)]
pub(crate) struct Group {
    /// In canonical order, as everything here.
    pub parts: Vec<Part>,
    /// The pins of the parts, one part after the other.
    pub pins: Vec<Pin>,
    pub nets: Vec<Net>,
    /// The pins of the nets, one net after the other.
    pub members: Vec<u32>,
    pub behaviours: Vec<Box<dyn Behaviour>>,
    /// The parts of the behaviours.
    pub reacting: Vec<u32>,
    /// Where the chips of this group are in the list of the kernel.
    pub cores: Range<usize>,
    pub chips: Vec<Chip>,
    pub bauds: Vec<Baud>,
    pub islands: Vec<Island>,
    /// The elements of the parts, one part after the other.
    pub elements: Vec<Wired>,
    /// What of them has not passed its maximum yet.
    pub watched: Vec<Watch>,
    pub closed_at: SimTime,
    /// An island without a solution holds the group at that time for ever.
    pub failed: Option<(SimTime, Fault)>,
    /// Slots: the pins; then [`MAX_TIMERS`] timers per behaviour; the inputs; the start; the samples; the elements.
    pub queue: Queue,
    pub inputs: BTreeMap<(SimTime, u32, u8), ControlValue>,
    /// Voltages that chips have asked for: when, the chip and its ticket; and the pin.
    pub samples: BTreeMap<(SimTime, u32, u16), u32>,
    /// Changes of pins and samples that chips have announced and that are still to come.
    pub planned: usize,
    pub most_planned: usize,
    pub log: Vec<Entry>,
    /// An input from outside has to be later than this.
    pub last: SimTime,
    /// Nets that could float unnoticed, until they are reported.
    pub floating: Vec<u32>,
    /// `None`: nobody has asked for meters, and nothing is added up.
    pub meters: Option<Box<Meters>>,
    pub scratch: Scratch,
}

/// The meters of a group. Numbers are places in `list`.
#[derive(Clone, Default)]
pub(crate) struct Meters {
    pub list: Vec<Meter>,
    /// Which ones look at each island, at each net that is in none, and at pins that are on a fixed net.
    of_island: Vec<Vec<u32>>,
    of_net: Vec<Vec<u32>>,
    of_pin: BTreeMap<u32, Vec<u32>>,
    /// Something they look at has changed in this instant.
    touched: Vec<u32>,
}

#[derive(Clone)]
pub(crate) struct Meter {
    /// The volts are those of the first end above the second.
    pub ends: [End; 2],
    /// The current is their sum.
    pub terms: Vec<Term>,
    /// Current from the first end to the second takes power, or gives it.
    pub takes: bool,
    pub touched: bool,
    pub sums: Sums,
}

#[derive(Clone)]
pub(crate) enum Sums {
    Here(Box<Running>),
    /// It is the share `place` of a meter of the kernel, and has these amperes.
    Share {
        meter: u32,
        place: u32,
        amps: f64,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum End {
    Fixed(f64),
    Net(u32),
}

/// A current that adds to that of a meter, or takes from it.
#[derive(Clone, Copy)]
pub(crate) struct Term {
    pub of: Flow,
    pub minus: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum Flow {
    /// The element of the group.
    Element(u32),
    /// What this pin drives; with `Some` only while it drives to that rail of its part.
    Drive(u32, Option<Level>),
}

#[derive(Clone)]
pub(crate) struct Part {
    /// In the whole circuit.
    pub ix: u32,
    pub first_pin: u32,
    pub pins: u16,
    pub first_element: u32,
    pub elements: u16,
    /// The most that one of its pins may drive.
    pub most_amps: f64,
    pub rails: Rails,
    pub inside: Inside,
    /// The first of each role, which stands for the others.
    pub supply_pin: Option<u16>,
    pub ground_pin: Option<u16>,
    pub controls: Vec<f64>,
    pub causes: Causes,
    /// It has reacted since the views closed.
    pub changed: bool,
    /// Reactions since `window` began, and the pins that caused them.
    pub reactions: u32,
    pub window: u64,
    pub busy_pins: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum Inside {
    /// It has elements, and nothing that acts.
    Nothing,
    Core(u32),
    Behaviour(u32),
}

#[derive(Clone)]
pub(crate) struct Pin {
    /// Local.
    pub part: u32,
    /// Of the part.
    pub number: u16,
    /// `None`: the net has the same voltage for ever.
    pub net: Option<u32>,
    /// It can drive: an `Io` pin.
    pub drives: bool,
    pub branch: Branch,
    /// Its input of the island, if the net is in one.
    pub place: u32,
    pub thresholds: Option<Thresholds>,
    pub level: Level,
    /// The last voltage of the net.
    pub seen: f64,
    /// Somebody wants to know its level changes.
    pub watched: bool,
    /// Earliest first. A behaviour has at most one, a chip any number.
    pub planned: VecDeque<(SimTime, Drive)>,
    /// The first pin that it was reported to drive against.
    pub rival: Option<u32>,
}

impl Wired {
    /// Its number in the list of the part.
    pub fn number_in(&self, part: &Part, all: &[Wired]) -> usize {
        let own = &all[part.first_element as usize..][..usize::from(part.elements)];
        let same = |e: &Wired| (e.island, e.number) == (self.island, self.number);
        own.iter().position(same).unwrap_or(0)
    }
}

/// An element of a part.
#[derive(Clone)]
pub(crate) struct Wired {
    /// Local.
    pub part: u32,
    /// Numbers of pins of the part.
    pub a: u16,
    pub b: u16,
    pub what: Element,
    pub most_reverse: Option<f64>,
    pub island: u32,
    /// The number in the circuit of the island.
    pub number: u32,
    /// Its input of the island; `None`: it never changes.
    pub place: Option<u32>,
    /// The value that comes when its slot is due.
    pub planned: f64,
}

/// The maximum of a mean between two closings of the views.
#[derive(Clone, Copy)]
pub(crate) enum Most {
    Amps(f64),
    Heat(Heat),
}

/// An element with such a maximum, and the sum of [`Sum`] for it when views closed.
#[derive(Clone)]
pub(crate) struct Watch {
    /// Local.
    pub element: u32,
    pub most: Most,
    pub last: f64,
}

impl Watch {
    /// The ones of the element with this number.
    pub fn of(element: u32, spec: &ElementSpec) -> impl Iterator<Item = Watch> {
        let amps = spec.most_amps.map(Most::Amps);
        let every = [amps, spec.most_heat.map(Most::Heat)].into_iter().flatten();
        every.map(move |most| Watch {
            element,
            most,
            last: 0.0,
        })
    }
}

/// What stands exactly as much as it gets is not over it. The last bits of a sum may say so.
const ROUNDING: f64 = 1.0 + 1e-9;

#[derive(Clone)]
pub(crate) struct Net {
    /// The island, and the number of the net in it.
    pub island: Option<(u32, u32)>,
    pub members: Range<usize>,
    pub touched: bool,
    pub floats: bool,
    /// The least that one of its pins stands to drive.
    pub least_amps: f64,
}

#[derive(Clone)]
pub(crate) struct Chip {
    pub part: u32,
    /// What [`Core::next_at`] said last. After a fault it stays there and nothing passes it.
    pub next: SimTime,
    pub fault: Option<Fault>,
}

/// The chip `core` tells the control of another part the length of a bit.
#[derive(Clone)]
pub(crate) struct Baud {
    pub core: u32,
    pub uart: u8,
    pub part: u32,
    pub control: u8,
}

/// Bytes that came in at this instant.
#[derive(Clone)]
pub(crate) struct Arrived {
    pub part: u32,
    pub control: u8,
    pub bytes: Vec<u8>,
}

/// Empty between two steps of the loop. Kept to save the allocations.
#[derive(Clone, Default)]
pub(crate) struct Scratch {
    touched: Vec<u32>,
    islands: Vec<u32>,
    woken: Vec<u32>,
    arrived: Vec<Arrived>,
    levels: Vec<(u32, PinIx, Level)>,
    sampled: Vec<(u32, u16, Option<f64>)>,
    one_chip: Vec<(PinIx, Level)>,
    out: Vec<CoreOutput>,
}

impl Group {
    /// Everything before this instant is done and will not change any more.
    pub fn front(&self) -> SimTime {
        match self.failed {
            Some((at, _)) => at,
            None => self.earliest().1.min(self.queue.next()),
        }
    }

    /// The chip that acts next, when, and when the next other one does. Ties go to the first chip; the
    /// rule of visibility makes that meaningless.
    fn earliest(&self) -> (usize, SimTime, SimTime) {
        let (mut chip, mut first, mut second) = (0, SimTime::NEVER, SimTime::NEVER);
        for (i, c) in self.chips.iter().enumerate() {
            if c.next < first {
                (chip, first, second) = (i, c.next, first);
            } else if c.next < second {
                second = c.next;
            }
        }
        (chip, first, second)
    }

    /// Runs until everything up to `target` is done, a chip has failed, or `work` or the room for
    /// `most_entries` in the log is used up; [`Group::front`] tells how far it has come. Where it stops
    /// never changes what happens. True: a chip has stopped at a breakpoint.
    pub fn advance(
        &mut self,
        cores: &mut [Box<dyn Core>],
        target: SimTime,
        work: &mut Work,
        most_entries: usize,
    ) -> bool {
        while self.failed.is_none() {
            let (chip, first, second) = self.earliest();
            let due = self.queue.next();
            let stop = due.min(target);
            if first > stop && due > target {
                self.last = self.last.max(target);
                return false;
            }
            let failed = first <= stop && self.chips[chip].fault.is_some();
            if failed || work.is_empty() || self.log.len() >= most_entries {
                return false;
            }
            if first > stop {
                self.instant(due, cores, work);
            } else if self.turn(chip, &mut *cores[chip], first, stop.min(second), work) {
                return true;
            }
        }
        false
    }

    /// One chip acts. True if somebody wants to look at it here.
    fn turn(
        &mut self,
        chip: usize,
        core: &mut dyn Core,
        first: SimTime,
        limit: SimTime,
        work: &mut Work,
    ) -> bool {
        work.take(1);
        let mut out = take(&mut self.scratch.out);
        let stop = core.run(limit, work, &mut out);
        let next = core.next_at();
        // Its last action has started at `next` or before.
        self.last = self.last.max(limit.min(next));
        self.chips[chip].next = next;
        // Not before the start of the action, whatever part of the run that was.
        let time = |o: &CoreOutput| match *o {
            CoreOutput::Drive { at, .. }
            | CoreOutput::Sample { at, .. }
            | CoreOutput::Baud { at, .. }
            | CoreOutput::Note { at, .. } => at,
        };
        let earliest = out.iter().map(time).min().unwrap_or(first).max(first);
        let mut fault = match stop {
            Stop::Fault(why) => Some((next.clamp(first, limit), Err(why.0))),
            _ if next < first => Some((first, Ok(Contract::WentBack))),
            Stop::Limit if next <= limit => Some((next, Ok(Contract::StoppedEarly))),
            _ => None,
        };
        for output in out.drain(..) {
            let result = if time(&output) < first {
                Err(Contract::OutputInThePast)
            } else {
                self.output(chip, output)
            };
            if let Err(why) = result {
                fault = Some((earliest, Ok(why)));
            }
        }
        self.scratch.out = out;
        if let Some((at, why)) = fault {
            self.fail(chip, at, why);
        }
        stop == Stop::Breakpoint
    }

    fn fail(&mut self, chip: usize, at: SimTime, why: Result<Contract, &'static str>) {
        let chip = &mut self.chips[chip];
        let part = PartIx(self.parts[chip.part as usize].ix);
        chip.next = at;
        chip.fault = Some(match why {
            Ok(contract) => Fault::Contract(part, contract),
            Err(code) => Fault::Core(part, code),
        });
    }

    fn output(&mut self, chip: usize, output: CoreOutput) -> Result<(), Contract> {
        let part = self.chips[chip].part;
        match output {
            CoreOutput::Drive { at, pin, drive } => {
                let Part {
                    first_pin, pins, ..
                } = self.parts[part as usize];
                if pin.0 >= pins {
                    return Err(Contract::UnknownPin);
                }
                let slot = first_pin + u32::from(pin.0);
                let pin = &mut self.pins[slot as usize];
                if at == SimTime::NEVER || !pin.drives {
                    return Ok(());
                }
                let place = pin.planned.partition_point(|p| p.0 < at);
                match pin.planned.get_mut(place) {
                    Some(same) if same.0 == at => same.1 = drive,
                    _ => {
                        pin.planned.insert(place, (at, drive));
                        self.planned += 1;
                    }
                }
                self.queue.set(slot, pin.planned[0].0);
                if self.planned > self.most_planned {
                    return Err(Contract::TooManyOutputs);
                }
            }
            CoreOutput::Sample { at, pin, ticket } => {
                let Part {
                    first_pin, pins, ..
                } = self.parts[part as usize];
                if pin.0 >= pins {
                    return Err(Contract::UnknownPin);
                }
                if at == SimTime::NEVER {
                    return Ok(());
                }
                let slot = first_pin + u32::from(pin.0);
                if self
                    .samples
                    .insert((at, chip as u32, ticket), slot)
                    .is_none()
                {
                    self.planned += 1;
                }
                self.plan_samples();
                if self.planned > self.most_planned {
                    return Err(Contract::TooManyOutputs);
                }
            }
            CoreOutput::Baud { at, uart, bit } => {
                for i in 0..self.bauds.len() {
                    let baud = &self.bauds[i];
                    if (baud.core, baud.uart) == (chip as u32, uart) {
                        let (part, control) = (baud.part, baud.control);
                        self.input(at, part, control, ControlValue::Number(bit.ps() as f64));
                    }
                }
            }
            CoreOutput::Note { at, what } => self.log.push(Entry {
                at,
                part: self.parts[part as usize].ix,
                what: What::Diagnostic(what),
            }),
        }
        Ok(())
    }

    /// From outside, or from a chip to the monitor of its serial port. `part` is local.
    pub fn input(&mut self, at: SimTime, part: u32, control: u8, value: ControlValue) {
        if at == SimTime::NEVER {
            return;
        }
        match (self.inputs.get_mut(&(at, part, control)), value) {
            (Some(ControlValue::Bytes(old)), ControlValue::Bytes(new)) => old.extend(new),
            (_, value) => {
                self.inputs.insert((at, part, control), value);
            }
        }
        self.plan_inputs();
    }

    fn plan_inputs(&mut self) {
        let next = self.inputs.keys().next().map_or(SimTime::NEVER, |k| k.0);
        self.queue.set(self.inputs_slot(), next);
    }

    fn plan_samples(&mut self) {
        let next = self.samples.keys().next().map_or(SimTime::NEVER, |k| k.0);
        self.queue.set(self.samples_slot(), next);
    }

    fn samples_slot(&self) -> u32 {
        self.inputs_slot() + 2
    }

    /// Volts of a pin above the ground of its part, as they were solved last; `None`: its net floats.
    fn volts_on(&self, slot: u32) -> Option<f64> {
        let pin = &self.pins[slot as usize];
        let net = pin.net.map(|net| &self.nets[net as usize]);
        let volts = match net {
            Some(net) if net.floats => return None,
            Some(net) => net.island.map_or(pin.seen, |(island, n)| {
                self.islands[island as usize].net(n as usize).0
            }),
            None => pin.seen,
        };
        let ground = self.parts[pin.part as usize].rails.branch(Drive::low(1.0));
        Some(volts - ground.volts)
    }

    fn timers(&self) -> u32 {
        self.pins.len() as u32
    }

    fn inputs_slot(&self) -> u32 {
        self.timers() + (self.behaviours.len() * MAX_TIMERS) as u32
    }

    pub fn slots(&self) -> usize {
        self.elements_slot() as usize + self.elements.len()
    }

    fn elements_slot(&self) -> u32 {
        self.inputs_slot() + 3
    }

    /// The first instant, at time 0: every net is solved and every part is called.
    pub fn plan_start(&mut self) {
        self.queue = Queue::new(self.slots());
        self.queue.set(self.inputs_slot() + 1, SimTime::ZERO);
    }

    /// The five steps of section 1.2. No chip can act at `t` or before any more.
    fn instant(&mut self, t: SimTime, cores: &mut [Box<dyn Core>], work: &mut Work) {
        self.last = self.last.max(t);
        // gather and apply
        while let Some(slot) = self.queue.take(t) {
            work.take(1);
            self.apply(t, slot);
        }
        // solve and sense
        let mut touched = take(&mut self.scratch.touched);
        for net in touched.drain(..) {
            self.solve(t, net, work);
        }
        self.scratch.touched = touched;
        let mut islands = take(&mut self.scratch.islands);
        for island in islands.drain(..) {
            self.settle(t, island, work);
        }
        self.scratch.islands = islands;
        if self.failed.is_some() {
            return;
        }
        if self.meters.is_some() {
            self.meter(t, work);
        }
        // react
        self.tell_chips(t, cores);
        let mut woken = take(&mut self.scratch.woken);
        work.take(woken.len() as u64);
        woken.sort_unstable();
        for part in woken.drain(..) {
            self.react(t, part);
        }
        self.scratch.woken = woken;
        self.scratch.arrived.clear();
    }

    fn apply(&mut self, t: SimTime, slot: u32) {
        let (timers, inputs) = (self.timers(), self.inputs_slot());
        if slot < timers {
            self.change_pin(t, slot);
        } else if slot < inputs {
            let timer = slot - timers;
            let behaviour = timer / MAX_TIMERS as u32;
            let part = self.reacting[behaviour as usize];
            self.cause(part, |c| c.timers |= 1 << (timer % MAX_TIMERS as u32));
        } else if slot == inputs {
            while let Some(entry) = self.inputs.first_entry().filter(|e| e.key().0 <= t) {
                let ((_, part, control), value) = entry.remove_entry();
                match value {
                    ControlValue::Number(number) => {
                        self.parts[part as usize].controls[usize::from(control)] = number;
                    }
                    ControlValue::Bytes(bytes) => self.scratch.arrived.push(Arrived {
                        part: self.parts[part as usize].ix,
                        control,
                        bytes,
                    }),
                }
                self.cause(part, |c| c.controls |= 1 << control);
            }
            self.plan_inputs();
        } else if slot == self.samples_slot() {
            // Nothing is solved yet: these are the voltages just before `t`.
            while let Some(entry) = self.samples.first_entry().filter(|e| e.key().0 <= t) {
                let ((_, chip, ticket), pin) = entry.remove_entry();
                self.planned -= 1;
                let volts = self.volts_on(pin);
                self.scratch.sampled.push((chip, ticket, volts));
            }
            self.plan_samples();
        } else if slot >= self.elements_slot() {
            let element = &self.elements[(slot - self.elements_slot()) as usize];
            let input = input_from(&element.what, element.planned);
            if let (Some(place), Some(input)) = (element.place, input) {
                let island = element.island;
                if self.islands[island as usize].set(place, input) {
                    self.touch_island(island);
                }
            }
        } else {
            self.start(t);
        }
    }

    fn start(&mut self, t: SimTime) {
        for net in 0..self.nets.len() as u32 {
            if self.nets[net as usize].island.is_none() {
                self.touch(net);
            }
        }
        for island in 0..self.islands.len() as u32 {
            self.touch_island(island);
        }
        for pin in 0..self.pins.len() {
            if self.pins[pin].net.is_none() {
                let volts = self.pins[pin].seen;
                self.sense(t, pin, volts);
            }
        }
        for part in 0..self.parts.len() as u32 {
            self.cause(part, |c| c.started = true);
        }
    }

    fn change_pin(&mut self, t: SimTime, slot: u32) {
        let pin = &mut self.pins[slot as usize];
        let Some((_, drive)) = pin.planned.pop_front() else {
            return;
        };
        if let Some(next) = pin.planned.front() {
            self.queue.set(slot, next.0);
        }
        let part = &self.parts[pin.part as usize];
        if let Inside::Core(_) = part.inside {
            self.planned -= 1;
        }
        let branch = part.rails.branch(drive);
        if branch != pin.branch {
            pin.branch = branch;
            let (net, place) = (pin.net, pin.place);
            // Not a net of its own: the voltage is fixed, and only the current can say something.
            let Some(net) = net else {
                if let Some(meters) = &mut self.meters {
                    meters.touch_pin(slot);
                }
                let amps = (branch.siemens * (branch.volts - pin.seen)).abs();
                self.check_amps(t, slot, amps);
                return;
            };
            if let Some((island, _)) = self.nets[net as usize].island {
                let input = [branch.volts.to_bits(), branch.siemens.to_bits()];
                self.islands[island as usize].set(place, input);
                self.touch_island(island);
            } else {
                self.touch(net);
            }
        }
    }

    fn touch_island(&mut self, island: u32) {
        let touched = &mut self.islands[island as usize].touched;
        if !*touched {
            *touched = true;
            self.scratch.islands.push(island);
        }
    }

    fn settle(&mut self, t: SimTime, number: u32, work: &mut Work) {
        let island = &mut self.islands[number as usize];
        let settled = match island.settle(t, work) {
            Ok(Settled::Same) => return,
            Ok(settled) => settled,
            Err(_) => {
                let first = self.parts_of(number).first().copied();
                let fault = Fault::SolverFailed(PartIx(first.unwrap_or(0)));
                // Of several at one instant the one that does not depend on the order.
                let first = self.failed.map_or(fault, |(_, f)| f.min_part(fault));
                self.failed = Some((t, first));
                return;
            }
        };
        if let Some(meters) = &mut self.meters {
            meters.touch_island(number);
        }
        for n in 0..self.islands[number as usize].nets.len() {
            let island = &self.islands[number as usize];
            let net = &mut self.nets[island.nets[n] as usize];
            let (volts, held) = island.net(n);
            // A net that floats keeps its levels: the charge on the gates is still there.
            net.floats = held == Held::Not;
            if !net.floats {
                for member in net.members.clone() {
                    self.sense(t, self.members[member] as usize, volts);
                }
            }
        }
        if settled == Settled::Solved {
            for n in 0..self.islands[number as usize].nets.len() {
                self.check_net(t, self.islands[number as usize].nets[n]);
            }
            self.check_reverse(t, number);
        }
    }

    /// Reports the pins of a net that give or take more than they stand: two that drive against each other
    /// together, and any other one alone.
    fn check_net(&mut self, t: SimTime, net: u32) {
        let pair = self.conflict(t, net);
        for member in self.nets[net as usize].members.clone() {
            let slot = self.members[member];
            if pair.is_none_or(|(a, b)| slot != a && slot != b) {
                self.check_amps(t, slot, self.gives(net, slot).abs());
            }
        }
    }

    /// Amperes from a pin into its net, from what was solved last. Of a bare net they are as exact as its
    /// voltage; [`Group::drive_amps`] is better and slower.
    fn gives(&self, net: u32, slot: u32) -> f64 {
        let pin = &self.pins[slot as usize];
        match self.nets[net as usize].island {
            Some((island, _)) => -self.islands[island as usize].amps(pin.place),
            None => pin.branch.siemens * (pin.branch.volts - pin.seen),
        }
    }

    /// Two outputs that drive against each other, one of them with more than it stands: the one that gives
    /// most and the one that takes most.
    fn conflict(&mut self, t: SimTime, net: u32) -> Option<(u32, u32)> {
        // Amperes of all, and those of the first with the most.
        let (mut give, mut take) = ((0.0, 0.0, None), (0.0, 0.0, None));
        for &slot in &self.members[self.nets[net as usize].members.clone()] {
            let amps = self.gives(net, slot);
            let side = if amps > 0.0 { &mut give } else { &mut take };
            side.0 += amps.abs();
            if amps.abs() > side.1 {
                (side.1, side.2) = (amps.abs(), Some(slot));
            }
        }
        let pair = (give.2?, take.2?);
        let between = f64::min(give.0, take.0);
        let of = |slot: u32| {
            let pin = &self.pins[slot as usize];
            (pin.number, &self.parts[pin.part as usize])
        };
        let (first, second) = (pair.0.min(pair.1), pair.0.max(pair.1));
        let ((one, part), (two, another)) = (of(first), of(second));
        let most = f64::min(part.most_amps, another.most_amps);
        if between <= most {
            return None;
        }
        let rivals = [first, second].map(|slot| self.pins[slot as usize].rival);
        let same = part.ix == another.ix;
        let entry = Entry {
            at: t,
            part: part.ix,
            what: What::Diagnostic(Diagnostic {
                code: Diagnostic::OUTPUT_CONFLICT,
                severity: Severity::Error,
                pins: if same { vec![one, two] } else { vec![one] },
                other: (!same).then_some((PartIx(another.ix), two)),
                values: vec![between, most],
            }),
        };
        // Of many pins that take turns not all pairs are named, but every pin is.
        let known = rivals[0] == Some(second) || rivals[1] == Some(first);
        if known || rivals.contains(&None) {
            self.pins[first as usize].rival.get_or_insert(second);
            self.pins[second as usize].rival.get_or_insert(first);
            self.log.push(entry);
        }
        Some(pair)
    }

    /// Reports junctions that stand against more than they are rated for. A remembered state has been looked
    /// at when it was solved.
    fn check_reverse(&mut self, t: SimTime, number: u32) {
        let island = &self.islands[number as usize];
        for &watched in &island.watched {
            let element = &self.elements[watched as usize];
            let most = element.most_reverse.unwrap_or(f64::INFINITY);
            let Some(volts) = island.reverse(element.number).filter(|&v| v > most) else {
                continue;
            };
            self.log.push(Entry {
                at: t,
                part: self.parts[element.part as usize].ix,
                what: What::Diagnostic(Diagnostic {
                    code: Diagnostic::REVERSED_PART,
                    severity: Severity::Warning,
                    pins: vec![element.a, element.b],
                    other: None,
                    values: vec![volts, most],
                }),
            });
        }
    }

    /// Reports a pin that drives more than it stands.
    fn check_amps(&mut self, t: SimTime, slot: u32, amps: f64) {
        let pin = &self.pins[slot as usize];
        let part = &self.parts[pin.part as usize];
        if amps > part.most_amps {
            self.log.push(Entry {
                at: t,
                part: part.ix,
                what: What::Diagnostic(Diagnostic {
                    code: Diagnostic::PIN_OVER_CURRENT,
                    severity: Severity::Error,
                    pins: vec![pin.number],
                    other: None,
                    values: vec![amps, part.most_amps],
                }),
            });
        }
    }

    /// The parts that have a pin or an element in an island, by their numbers in the circuit and in that
    /// order.
    pub fn parts_of(&self, island: u32) -> Vec<u32> {
        let drives = &self.islands[island as usize].drives;
        let drives = drives.iter().map(|&p| self.pins[p as usize].part);
        let elements = self.elements.iter().filter(|e| e.island == island);
        let mut parts: Vec<u32> = drives.chain(elements.map(|e| e.part)).collect();
        parts.sort_unstable();
        parts.dedup();
        let ix = |p: &u32| self.parts[*p as usize].ix;
        parts.iter().map(ix).collect()
    }

    /// Voltage of a net and what gives it.
    pub fn net_volts(&self, net: u32) -> (f64, Held) {
        let net = &self.nets[net as usize];
        if let Some((island, n)) = net.island {
            return self.islands[island as usize].net(n as usize);
        }
        let pins = self.members[net.members.clone()].iter();
        let pins = pins.map(|&p| &self.pins[p as usize]);
        let best = pins.clone().map(|p| p.branch.siemens).fold(0.0, f64::max);
        let volts = pins.clone().next().map_or(0.0, |p| p.seen);
        let held = if net.floats || best <= 0.0 {
            Held::Not
        } else if best < LEAST_FIRM {
            Held::Barely
        } else {
            Held::Firmly
        };
        (volts, held)
    }

    /// Amperes from a pin of a part into its net, or into the wire if the voltage of the net is fixed.
    pub fn pin_amps(&self, part: u32, number: u16) -> f64 {
        let of = &self.parts[part as usize];
        let first = of.first_pin as usize;
        let slot = first + usize::from(number);
        let mut amps = self.drive_amps(slot);
        let elements = of.first_element as usize..;
        for e in &self.elements[elements][..usize::from(of.elements)] {
            let through = self.islands[e.island as usize].amps(e.number);
            if e.a == number {
                amps -= through;
            }
            if e.b == number {
                amps += through;
            }
        }
        // What the drives of the part give comes from its supply pins.
        let high = |p: &Pin| p.branch.volts > of.rails.ground;
        let supplies = (of.supply_pin == Some(number)).then_some(true);
        if let Some(side) = supplies.or((of.ground_pin == Some(number)).then_some(false)) {
            for slot in first..first + usize::from(of.pins) {
                if high(&self.pins[slot]) == side || of.supply_pin.is_none() {
                    amps -= self.drive_amps(slot);
                }
            }
        }
        amps
    }

    /// The currents of [`Group::pin_amps`], for a meter.
    pub fn terms(&self, part: u32, number: u16, minus: bool, out: &mut Vec<Term>) {
        let of = &self.parts[part as usize];
        let slot = of.first_pin + u32::from(number);
        if self.pins[slot as usize].drives {
            let of = Flow::Drive(slot, None);
            out.push(Term { of, minus });
        }
        for e in of.first_element..of.first_element + u32::from(of.elements) {
            let element = &self.elements[e as usize];
            for (pin, leaves) in [(element.a, true), (element.b, false)] {
                if pin == number {
                    let (of, minus) = (Flow::Element(e), minus ^ leaves);
                    out.push(Term { of, minus });
                }
            }
        }
        let rail = match number {
            n if of.supply_pin == Some(n) => Level::High,
            n if of.ground_pin == Some(n) => Level::Low,
            _ => return,
        };
        for slot in of.first_pin..of.first_pin + u32::from(of.pins) {
            if self.pins[slot as usize].drives {
                let of = Flow::Drive(slot, of.supply_pin.map(|_| rail));
                out.push(Term { of, minus: !minus });
            }
        }
    }

    fn flow(&self, flow: Flow) -> f64 {
        match flow {
            Flow::Element(e) => {
                let e = &self.elements[e as usize];
                self.islands[e.island as usize].amps(e.number)
            }
            Flow::Drive(slot, rail) => {
                let pin = &self.pins[slot as usize];
                let ground = self.parts[pin.part as usize].rails.ground;
                let to = Level::from(pin.branch.volts > ground);
                if rail.is_none_or(|rail| rail == to) {
                    self.drive_amps(slot as usize)
                } else {
                    0.0
                }
            }
        }
    }

    pub fn stay(&self, meter: &Meter) -> Stay {
        let volts = meter.ends.map(|end| match end {
            End::Fixed(volts) => volts,
            End::Net(net) => {
                let of = &self.nets[net as usize];
                if let Some((island, n)) = of.island {
                    self.islands[island as usize].net(n as usize).0
                } else {
                    let first = self.members[of.members.clone()].first();
                    first.map_or(0.0, |&pin| self.pins[pin as usize].seen)
                }
            }
        });
        let volts = volts[0] - volts[1];
        let mut amps = 0.0;
        for term in &meter.terms {
            let flow = self.flow(term.of);
            amps += if term.minus { -flow } else { flow };
        }
        let watts = volts * amps;
        let gives = if meter.takes { -watts } else { watts };
        Stay { volts, amps, gives }
    }

    /// From now on these are the meters.
    pub fn start_meters(&mut self, list: Vec<Meter>) {
        /// Where a change matters to a meter.
        enum At {
            Island(u32),
            Net(u32),
            Pin(u32),
        }
        let mut meters = Meters {
            of_island: vec![Vec::new(); self.islands.len()],
            of_net: vec![Vec::new(); self.nets.len()],
            ..Meters::default()
        };
        let net = |net: u32| match self.nets[net as usize].island {
            Some((island, _)) => At::Island(island),
            None => At::Net(net),
        };
        for (number, meter) in (0..).zip(&list) {
            let ends = meter.ends.iter().filter_map(|end| match *end {
                End::Fixed(_) => None,
                End::Net(n) => Some(net(n)),
            });
            let terms = meter.terms.iter().map(|term| match term.of {
                Flow::Element(e) => At::Island(self.elements[e as usize].island),
                Flow::Drive(slot, _) => self.pins[slot as usize].net.map_or(At::Pin(slot), net),
            });
            for at in ends.chain(terms) {
                match at {
                    At::Island(island) => meters.of_island[island as usize].push(number),
                    At::Net(net) => meters.of_net[net as usize].push(number),
                    At::Pin(slot) => meters.of_pin.entry(slot).or_default().push(number),
                }
            }
        }
        for lookers in meters.of_island.iter_mut().chain(&mut meters.of_net) {
            lookers.dedup();
        }
        meters.list = list;
        self.log.retain(|e| !matches!(e.what, What::Flow { .. }));
        self.meters = (!meters.list.is_empty()).then(|| Box::new(meters));
    }

    /// The meters that look at something that has changed in this instant.
    fn meter(&mut self, t: SimTime, work: &mut Work) {
        let Some(mut meters) = self.meters.take() else {
            return;
        };
        let mut touched = take(&mut meters.touched);
        for number in touched.drain(..) {
            let stay = self.stay(&meters.list[number as usize]);
            let meter = &mut meters.list[number as usize];
            meter.touched = false;
            work.take(1 + meter.terms.len() as u64);
            match &mut meter.sums {
                Sums::Here(running) => running.change(t, stay),
                Sums::Share { meter, place, amps } => {
                    if stay.amps.to_bits() != amps.to_bits() {
                        *amps = stay.amps;
                        self.log.push(Entry {
                            at: t,
                            part: u32::MAX,
                            what: What::Flow {
                                meter: *meter,
                                place: *place,
                                amps: *amps,
                            },
                        });
                    }
                }
            }
        }
        meters.touched = touched;
        self.meters = Some(meters);
    }

    fn drive_amps(&self, slot: usize) -> f64 {
        let pin = &self.pins[slot];
        let net = pin.net.map(|n| &self.nets[n as usize]);
        match net.map(|n| (n.island, n.floats)) {
            _ if !pin.drives => 0.0,
            Some((Some((island, _)), _)) => -self.islands[island as usize].amps(pin.place),
            Some((None, true)) => 0.0,
            _ => {
                let amps = |p: &Pin| p.branch.siemens * (p.branch.volts - p.seen);
                let Some(net) = net else { return amps(pin) };
                // The voltage of the net is rounded, which is much to a strong drive: it gives what the
                // others take.
                let all = &self.members[net.members.clone()];
                let of = |slot: u32| &self.pins[slot as usize];
                let stronger = |a: u32, &b: &u32| {
                    let more = of(b).branch.siemens > of(a).branch.siemens;
                    if more {
                        b
                    } else {
                        a
                    }
                };
                let strongest = all.iter().fold(all[0], stronger);
                if strongest as usize == slot {
                    let others = all.iter().filter(|&&s| s != strongest);
                    0.0 - others.map(|&s| amps(of(s))).sum::<f64>()
                } else {
                    amps(pin)
                }
            }
        }
    }

    fn touch(&mut self, net: u32) {
        let touched = &mut self.nets[net as usize].touched;
        if !*touched {
            *touched = true;
            self.scratch.touched.push(net);
        }
    }

    fn solve(&mut self, t: SimTime, number: u32, work: &mut Work) {
        let net = &mut self.nets[number as usize];
        net.touched = false;
        let members = net.members.clone();
        work.take(members.len() as u64);
        let branches = self.members[members.clone()].iter();
        let solved = solve(branches.map(|&pin| self.pins[pin as usize].branch));
        net.floats = solved.is_none();
        let least_amps = net.least_amps;
        if let Some(meters) = &mut self.meters {
            meters.touch_net(number);
        }
        // A net that floats keeps its voltage and its levels.
        if let Some((volts, most)) = solved {
            for member in members {
                self.sense(t, self.members[member] as usize, volts);
            }
            // Never for an output with nothing against it, so its edges cost nothing more.
            if most > least_amps {
                self.check_net(t, number);
            }
        }
    }

    fn sense(&mut self, t: SimTime, pin: usize, volts: f64) {
        let pin = &mut self.pins[pin];
        pin.seen = volts;
        let Some(thresholds) = pin.thresholds else {
            return;
        };
        let level = thresholds.read(volts, pin.level);
        if level == pin.level {
            return;
        }
        pin.level = level;
        let (part, number) = (pin.part, pin.number);
        if pin.watched {
            self.log.push(Entry {
                at: t,
                part: self.parts[part as usize].ix,
                what: What::Level { pin: number, level },
            });
        }
        match self.parts[part as usize].inside {
            Inside::Core(chip) => self.scratch.levels.push((chip, PinIx(number), level)),
            Inside::Behaviour(_) => self.cause(part, |c| c.pins |= 1 << number),
            Inside::Nothing => {}
        }
    }

    fn cause(&mut self, part: u32, add: impl FnOnce(&mut Causes)) {
        let causes = &mut self.parts[part as usize].causes;
        if !causes.any() {
            self.scratch.woken.push(part);
        }
        add(causes);
    }

    fn tell_chips(&mut self, t: SimTime, cores: &mut [Box<dyn Core>]) {
        for i in 0..self.scratch.sampled.len() {
            let (chip, ticket, volts) = self.scratch.sampled[i];
            let chip = chip as usize;
            if self.chips[chip].fault.is_none() {
                cores[chip].sampled(t, ticket, volts);
                self.told(t, chip, &*cores[chip]);
            }
        }
        self.scratch.sampled.clear();
        let mut levels = take(&mut self.scratch.levels);
        levels.sort_unstable_by_key(|l| (l.0, l.1));
        for changes in levels.chunk_by(|a, b| a.0 == b.0) {
            let chip = changes[0].0 as usize;
            if self.chips[chip].fault.is_some() {
                continue;
            }
            let pins = &mut self.scratch.one_chip;
            pins.clear();
            pins.extend(changes.iter().map(|&(_, pin, level)| (pin, level)));
            cores[chip].input(t, pins);
            self.told(t, chip, &*cores[chip]);
        }
        levels.clear();
        self.scratch.levels = levels;
    }

    /// A chip has heard of something at `t`: it may do something else next now, but not at `t`.
    fn told(&mut self, t: SimTime, chip: usize, core: &dyn Core) {
        let next = core.next_at();
        self.chips[chip].next = next;
        if next <= t {
            self.fail(chip, t.after(Span::from_ps(1)), Ok(Contract::ActsTooEarly));
        }
    }

    fn react(&mut self, t: SimTime, part: u32) {
        let first_timer_slot = self.timers();
        let first_element_slot = self.elements_slot();
        let part = &mut self.parts[part as usize];
        let causes = take(&mut part.causes);
        let Inside::Behaviour(behaviour) = part.inside else {
            return;
        };
        part.changed = true;
        part.count_reaction(t, &causes, &mut self.log);
        let pins = part.first_pin as usize..part.first_pin as usize + usize::from(part.pins);
        let elements = &mut self.elements[part.first_element as usize..];
        let mut ctx = Ctx {
            now: t,
            part: part.ix,
            pins: &mut self.pins[pins],
            first_pin_slot: part.first_pin,
            first_timer_slot: first_timer_slot + behaviour * MAX_TIMERS as u32,
            elements: &mut elements[..usize::from(part.elements)],
            first_element_slot: first_element_slot + part.first_element,
            queue: &mut self.queue,
            controls: &part.controls,
            arrived: &self.scratch.arrived,
            log: &mut self.log,
        };
        self.behaviours[behaviour as usize].react(&causes, &mut ctx);
    }

    /// What [`Group::close`] looks at, for [`Work`].
    pub fn closing_work(&self) -> u64 {
        let states = |watch: &Watch| {
            let island = self.elements[watch.element as usize].island;
            1 + self.islands[island as usize].states()
        };
        let watched: usize = self.watched.iter().map(states).sum();
        (1 + self.floating.len() + watched) as u64
    }

    /// The mean current or power since the last closing of the elements that have a maximum.
    fn measure(&mut self, t: SimTime) {
        let ps = t.since(self.closed_at).ps() as f64;
        self.closed_at = t;
        let Group {
            watched,
            elements,
            islands,
            parts,
            log,
            ..
        } = self;
        watched.retain_mut(|watch| {
            let element = &elements[watch.element as usize];
            let junction = matches!(element.what, Element::Junction { .. });
            let (of, code, times, most) = match watch.most {
                Most::Amps(most) if junction => {
                    (Sum::Amps, Diagnostic::LED_OVER_CURRENT, 1.0, most)
                }
                Most::Amps(most) => (Sum::Size, Diagnostic::PART_OVER_CURRENT, 1.0, most),
                Most::Heat(heat) => {
                    let Heat { watts, ohms } = heat;
                    (Sum::Square, Diagnostic::PART_OVER_POWER, ohms, watts)
                }
            };
            let sum = islands[element.island as usize].sum(of, element.number, t);
            let mean = ((sum - watch.last) / ps).abs() * times;
            watch.last = sum;
            let over = mean > most * ROUNDING;
            if over {
                log.push(Entry {
                    at: t,
                    part: parts[element.part as usize].ix,
                    what: What::Diagnostic(Diagnostic {
                        code,
                        severity: Severity::Warning,
                        pins: vec![element.a, element.b],
                        other: None,
                        values: vec![mean, most],
                    }),
                });
            }
            !over
        });
    }

    /// The views of all parts that have reacted since the last time, and the nets that float now.
    pub fn close(&mut self, t: SimTime, mut show: impl FnMut(u32, u8, crate::ViewValue)) {
        self.measure(t);
        let mut out = Vec::new();
        for part in &mut self.parts {
            if let (true, Inside::Behaviour(b)) = (take(&mut part.changed), part.inside) {
                self.behaviours[b as usize].view(&mut ViewWriter { out: &mut out });
                for (view, value) in out.drain(..) {
                    show(part.ix, view, value);
                }
            }
        }
        let Group {
            floating,
            nets,
            members,
            pins,
            parts,
            log,
            ..
        } = self;
        floating.retain(|&net| {
            let net = &nets[net as usize];
            let reader = members[net.members.clone()]
                .iter()
                .map(|&pin| &pins[pin as usize])
                .find(|pin| pin.thresholds.is_some());
            if let (true, Some(pin)) = (net.floats, reader) {
                log.push(Entry {
                    at: t,
                    part: parts[pin.part as usize].ix,
                    what: What::Diagnostic(Diagnostic {
                        code: Diagnostic::FLOATING_INPUT,
                        severity: Severity::Warning,
                        pins: vec![pin.number],
                        other: None,
                        values: Vec::new(),
                    }),
                });
            }
            !net.floats
        });
    }
}

impl Meters {
    fn touch_island(&mut self, island: u32) {
        Meters::touch(
            &self.of_island[island as usize],
            &mut self.list,
            &mut self.touched,
        );
    }

    fn touch_net(&mut self, net: u32) {
        Meters::touch(
            &self.of_net[net as usize],
            &mut self.list,
            &mut self.touched,
        );
    }

    fn touch_pin(&mut self, slot: u32) {
        if let Some(lookers) = self.of_pin.get(&slot) {
            Meters::touch(lookers, &mut self.list, &mut self.touched);
        }
    }

    fn touch(lookers: &[u32], list: &mut [Meter], touched: &mut Vec<u32>) {
        for &number in lookers {
            let meter = &mut list[number as usize];
            if !meter.touched {
                meter.touched = true;
                touched.push(number);
            }
        }
    }
}

impl Part {
    fn count_reaction(&mut self, t: SimTime, causes: &Causes, log: &mut Vec<Entry>) {
        let window = t.ps() / WINDOW.ps();
        if window != self.window {
            (self.window, self.reactions, self.busy_pins) = (window, 0, 0);
        }
        self.reactions += 1;
        self.busy_pins |= causes.pins;
        if self.reactions == MOST_REACTIONS + 1 {
            // An input that swings makes the part react twice per period.
            let swings = f64::from(self.reactions) / 2.0;
            let seconds = (t.ps() - window * WINDOW.ps()) as f64 / 1e12;
            log.push(Entry {
                at: t,
                part: self.ix,
                what: What::Diagnostic(Diagnostic {
                    code: Diagnostic::FAST_OSCILLATION,
                    severity: Severity::Warning,
                    pins: (0..64).filter(|&p| self.busy_pins >> p & 1 != 0).collect(),
                    other: None,
                    values: vec![swings / seconds],
                }),
            });
        }
    }
}
