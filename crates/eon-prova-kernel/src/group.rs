// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Chips, parts and nets that can influence each other, and the loop that runs them
//! (docs/architecture.md, sections 1.2, 4.2 and 7).

use crate::diagnostic::{Contract, Fault};
use crate::log::{Entry, What};
use crate::net::{solve, Branch, Rails, Thresholds};
use crate::part::MAX_TIMERS;
use crate::queue::Queue;
use crate::{
    Behaviour, Causes, ControlValue, Core, CoreOutput, Ctx, Diagnostic, Drive, Level, PartIx,
    PinIx, Severity, Stop, ViewWriter, Work,
};
use eon_prova_time::{SimTime, Span};
use std::collections::{BTreeMap, VecDeque};
use std::mem::take;
use std::ops::Range;

/// A part that reacts more than 10^7 times per simulated second is reported. It is counted in windows of
/// this length: a shorter one would report a burst on an SPI clock, a longer one would come minutes late.
const WINDOW: Span = Span::from_ms(10);
const MOST_REACTIONS: u32 = 100_000;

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
    /// Slots: the pins; then [`MAX_TIMERS`] timers per behaviour; the inputs; the start.
    pub queue: Queue,
    pub inputs: BTreeMap<(SimTime, u32, u8), ControlValue>,
    /// Changes of pins that chips have announced and that are still to come.
    pub planned: usize,
    pub most_planned: usize,
    pub log: Vec<Entry>,
    /// An input from outside has to be later than this.
    pub last: SimTime,
    /// Nets that could float unnoticed, until they are reported.
    pub floating: Vec<u32>,
    pub scratch: Scratch,
}

#[derive(Clone)]
pub(crate) struct Part {
    /// In the whole circuit.
    pub ix: u32,
    pub first_pin: u32,
    pub pins: u16,
    pub rails: Rails,
    pub inside: Inside,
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
    pub thresholds: Option<Thresholds>,
    pub level: Level,
    /// The last voltage of the net.
    pub seen: f64,
    /// Somebody wants to know its level changes.
    pub watched: bool,
    /// Earliest first. A behaviour has at most one, a chip any number.
    pub planned: VecDeque<(SimTime, Drive)>,
}

#[derive(Clone)]
pub(crate) struct Net {
    pub members: Range<usize>,
    pub touched: bool,
    pub floats: bool,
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
    woken: Vec<u32>,
    arrived: Vec<Arrived>,
    levels: Vec<(u32, PinIx, Level)>,
    one_chip: Vec<(PinIx, Level)>,
    out: Vec<CoreOutput>,
}

/// Why [`Group::advance`] has returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Advance {
    /// Everything up to the target is done.
    Done,
    Budget,
    /// The log has to be emptied first.
    Log,
    Paused,
    Failed(Fault),
}

impl Group {
    /// Everything before this instant is done and will not change any more.
    pub fn front(&self) -> SimTime {
        self.earliest().1.min(self.queue.next())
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

    /// Runs until everything up to `target` is done, or as far as `work` and `most_entries` in the log
    /// allow. Where it stops never changes what happens.
    pub fn advance(
        &mut self,
        cores: &mut [Box<dyn Core>],
        target: SimTime,
        work: &mut Work,
        most_entries: usize,
    ) -> Advance {
        loop {
            let (chip, first, second) = self.earliest();
            let due = self.queue.next();
            let stop = due.min(target);
            if first > stop && due > target {
                self.last = self.last.max(target);
                return Advance::Done;
            }
            if first <= stop {
                if let Some(fault) = self.chips[chip].fault {
                    return Advance::Failed(fault);
                }
            }
            if work.is_empty() {
                return Advance::Budget;
            }
            if self.log.len() >= most_entries {
                return Advance::Log;
            }
            if first > stop {
                self.instant(due, cores, work);
            } else if self.turn(chip, &mut *cores[chip], first, stop.min(second), work) {
                return Advance::Paused;
            }
        }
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

    fn timers(&self) -> u32 {
        self.pins.len() as u32
    }

    fn inputs_slot(&self) -> u32 {
        self.timers() + (self.behaviours.len() * MAX_TIMERS) as u32
    }

    pub fn slots(&self) -> usize {
        self.inputs_slot() as usize + 2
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
            self.change_pin(slot);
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
        } else {
            self.start(t);
        }
    }

    fn start(&mut self, t: SimTime) {
        for net in 0..self.nets.len() as u32 {
            self.touch(net);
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

    fn change_pin(&mut self, slot: u32) {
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
            if let Some(net) = pin.net {
                self.touch(net);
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

    fn solve(&mut self, t: SimTime, net: u32, work: &mut Work) {
        let net = &mut self.nets[net as usize];
        net.touched = false;
        let members = net.members.clone();
        work.take(members.len() as u64);
        let branches = self.members[members.clone()].iter();
        let volts = solve(branches.map(|&pin| self.pins[pin as usize].branch));
        net.floats = volts.is_none();
        // A net that floats keeps its voltage and its levels.
        if let Some(volts) = volts {
            for member in members {
                self.sense(t, self.members[member] as usize, volts);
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
            let next = cores[chip].next_at();
            self.chips[chip].next = next;
            if next <= t {
                self.fail(chip, t.after(Span::from_ps(1)), Ok(Contract::ActsTooEarly));
            }
        }
        levels.clear();
        self.scratch.levels = levels;
    }

    fn react(&mut self, t: SimTime, part: u32) {
        let first_timer_slot = self.timers();
        let part = &mut self.parts[part as usize];
        let causes = take(&mut part.causes);
        let Inside::Behaviour(behaviour) = part.inside else {
            return;
        };
        part.changed = true;
        part.count_reaction(t, &causes, &mut self.log);
        let pins = part.first_pin as usize..part.first_pin as usize + usize::from(part.pins);
        let mut ctx = Ctx {
            now: t,
            part: part.ix,
            pins: &mut self.pins[pins],
            first_pin_slot: part.first_pin,
            first_timer_slot: first_timer_slot + behaviour * MAX_TIMERS as u32,
            queue: &mut self.queue,
            controls: &part.controls,
            arrived: &self.scratch.arrived,
            log: &mut self.log,
        };
        self.behaviours[behaviour as usize].react(&causes, &mut ctx);
    }

    /// The views of all parts that have reacted since the last time, and the nets that float now.
    pub fn close(&mut self, t: SimTime, mut show: impl FnMut(u32, u8, crate::ViewValue)) {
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
                        values: Vec::new(),
                    }),
                });
            }
            !net.floats
        });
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
                    values: vec![swings / seconds],
                }),
            });
        }
    }
}
