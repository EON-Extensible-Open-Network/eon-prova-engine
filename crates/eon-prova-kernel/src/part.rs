// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What the kernel asks of a part that reacts (docs/architecture.md, section 5.1).

use crate::group::{Arrived, Pin, Wired};
use crate::log::{Entry, What};
use crate::queue::Queue;
use crate::{Delay, Diagnostic, Drive, Level};
use eon_prova_time::SimTime;

/// A part with something inside that reacts: a gate, a sensor, a display. At most [`MAX_PINS`] pins,
/// [`MAX_TIMERS`] timers and [`MAX_CONTROLS`] controls. All of its state is plain data.
pub trait Behaviour: Send {
    /// Called at most once per instant, with everything that happened to the part in it. All parts see the
    /// same circuit and can only plan for later, so the order in which they are called does not matter.
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>);

    /// What a window shows of the part. Called when views close and the part has reacted since the last
    /// time; it depends on the state only.
    fn view(&self, _out: &mut ViewWriter<'_>) {}

    fn boxed_clone(&self) -> Box<dyn Behaviour>;
}

impl Clone for Box<dyn Behaviour> {
    fn clone(&self) -> Self {
        (**self).boxed_clone()
    }
}

pub const MAX_PINS: usize = 64;
pub const MAX_TIMERS: usize = 32;
pub const MAX_CONTROLS: usize = 32;

/// Why a part is called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Causes {
    pub(crate) started: bool,
    pub(crate) pins: u64,
    pub(crate) timers: u32,
    pub(crate) controls: u32,
}

impl Causes {
    /// The simulation has begun: the first call every part gets, at time 0.
    pub const fn started(&self) -> bool {
        self.started
    }

    /// The level that this pin reads has changed.
    pub const fn pin(&self, pin: u8) -> bool {
        (pin as usize) < MAX_PINS && self.pins >> pin & 1 != 0
    }

    pub const fn timer(&self, timer: u8) -> bool {
        (timer as usize) < MAX_TIMERS && self.timers >> timer & 1 != 0
    }

    /// Somebody has moved this control, or has sent it bytes.
    pub const fn control(&self, control: u8) -> bool {
        (control as usize) < MAX_CONTROLS && self.controls >> control & 1 != 0
    }

    pub(crate) fn any(&self) -> bool {
        *self != Causes::default()
    }
}

/// What a part sees and can do while it reacts. Pins, timers and controls that it does not have are
/// ignored, and read as low or 0.
pub struct Ctx<'a> {
    pub(crate) now: SimTime,
    pub(crate) part: u32,
    pub(crate) pins: &'a mut [Pin],
    pub(crate) first_pin_slot: u32,
    pub(crate) first_timer_slot: u32,
    pub(crate) elements: &'a mut [Wired],
    pub(crate) first_element_slot: u32,
    pub(crate) queue: &'a mut Queue,
    pub(crate) controls: &'a [f64],
    pub(crate) arrived: &'a [Arrived],
    pub(crate) log: &'a mut Vec<Entry>,
}

impl Ctx<'_> {
    pub const fn now(&self) -> SimTime {
        self.now
    }

    /// Of a pin that was declared with a [`crate::Sense`].
    pub fn level(&self, pin: u8) -> Level {
        self.pins
            .get(usize::from(pin))
            .map_or(Level::Low, |p| p.level)
    }

    /// Above the common reference of the circuit. A net that floats keeps its last voltage.
    pub fn volts(&self, pin: u8) -> f64 {
        self.pins.get(usize::from(pin)).map_or(0.0, |p| p.seen)
    }

    /// The last value of a control.
    pub fn control(&self, control: u8) -> f64 {
        self.controls
            .get(usize::from(control))
            .copied()
            .unwrap_or(0.0)
    }

    /// What came in through this control at this instant, for example typed into a serial monitor.
    pub fn bytes(&self, control: u8) -> &[u8] {
        let mine = |a: &&Arrived| a.part == self.part && a.control == control;
        self.arrived.iter().find(mine).map_or(&[], |a| &a.bytes)
    }

    /// After `after` the pin does this. It replaces what is still planned for the pin (inertial delay), also
    /// when both are the same: a gate that plans its output again at every change of an input would push
    /// it away for ever, so it plans only what differs from its last plan.
    pub fn drive(&mut self, pin: u8, drive: Drive, after: Delay) {
        let Some(p) = self.pins.get_mut(usize::from(pin)).filter(|p| p.drives) else {
            return;
        };
        let at = self.now.after(after.span());
        p.planned.clear();
        if at != SimTime::NEVER {
            p.planned.push_back((at, drive));
        }
        self.queue.set(self.first_pin_slot + u32::from(pin), at);
    }

    /// After `after` the element has this value: a resistor these ohms, a switch is open at 0 and closed at
    /// anything else, a source has these volts. A value outside the range of the solver becomes the end of
    /// it. It replaces what is still planned for the element. A junction has no value.
    pub fn set_element(&mut self, element: u16, value: f64, after: Delay) {
        if let Some(e) = self.elements.get_mut(usize::from(element)) {
            e.planned = value;
            let slot = self.first_element_slot + u32::from(element);
            self.queue.set(slot, self.now.after(after.span()));
        }
    }

    /// Calls the part again after `after`. Each timer has one time: a new one replaces it.
    pub fn wake(&mut self, timer: u8, after: Delay) {
        if usize::from(timer) < MAX_TIMERS {
            let slot = self.first_timer_slot + u32::from(timer);
            self.queue.set(slot, self.now.after(after.span()));
        }
    }

    pub fn cancel(&mut self, timer: u8) {
        if usize::from(timer) < MAX_TIMERS {
            self.queue.clear(self.first_timer_slot + u32::from(timer));
        }
    }

    /// One more byte for [`crate::Kernel::serial`].
    pub fn serial(&mut self, port: u8, byte: u8) {
        self.serial_since(self.now, port, byte);
    }

    /// The same for a byte that has been on its way since `began`, and is known only now.
    pub fn serial_since(&mut self, began: SimTime, port: u8, byte: u8) {
        self.note(What::Serial { port, byte, began });
    }

    pub fn warn(&mut self, what: Diagnostic) {
        self.note(What::Diagnostic(what));
    }

    fn note(&mut self, what: What) {
        self.log.push(Entry {
            at: self.now,
            part: self.part,
            what,
        });
    }
}

/// One value that a window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewValue {
    Level(Level),
    Number(f64),
}

impl ViewValue {
    /// The kind and the bytes of the frame format (docs/architecture.md, section 9).
    pub(crate) fn encode(self) -> (u8, [u8; 8], usize) {
        let mut bytes = [0; 8];
        match self {
            ViewValue::Level(level) => {
                bytes[0] = u8::from(level.is_high());
                (0, bytes, 1)
            }
            ViewValue::Number(number) => (1, number.to_le_bytes(), 8),
        }
    }
}

/// Takes the views of one part. The number of a view is the part's own.
pub struct ViewWriter<'a> {
    pub(crate) out: &'a mut Vec<(u8, ViewValue)>,
}

impl ViewWriter<'_> {
    pub fn level(&mut self, view: u8, level: Level) {
        self.out.push((view, ViewValue::Level(level)));
    }

    pub fn number(&mut self, view: u8, number: f64) {
        self.out.push((view, ViewValue::Number(number)));
    }
}
