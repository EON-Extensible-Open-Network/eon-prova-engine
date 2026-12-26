// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! Timer/counters of 8 and 16 bits. In avr8js every step of the counter is an event. Here only a step that
//! shows is one: it sets a flag, asks for an interrupt, moves a pin or takes over new compare values. The
//! steps before it are made up for in one go, and nobody can tell the difference.

use crate::cpu::{Cpu, Event};
use crate::gpio::{PinOverride, Ports, PORT_B, PORT_D};
use crate::interrupt::Interrupt;

/// Compare unit A, B or C.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompareConfig {
    /// The low byte of its compare register; 0 when the timer does not have this unit.
    pub ocr: u16,
    /// Vector address.
    pub interrupt: u8,
    /// The bit of its flag in TIFR.
    pub flag: u8,
    /// The bit of its interrupt enable in TIMSK.
    pub enable: u8,
    /// PORT register and bit of its pin.
    pub port: u16,
    pub pin: u8,
}

/// Addresses are data addresses, that of the low byte for 16-bit registers. 0 stands for "does not have".
#[derive(Clone, Copy, Debug)]
pub struct TimerConfig {
    /// 16 bits instead of 8.
    pub wide: bool,
    /// Clock cycles per step for each value of CS; 0 when it stands still.
    pub dividers: [u16; 8],
    pub compare: [CompareConfig; 3],
    pub overflow_interrupt: u8,
    /// TOV in TIFR and TOIE in TIMSK.
    pub overflow_flag: u8,
    pub overflow_enable: u8,
    pub tifr: u16,
    pub icr: u16,
    pub tcnt: u16,
    pub tccra: u16,
    pub tccrb: u16,
    pub tccrc: u16,
    pub timsk: u16,
    /// PORT register and bit of the pin whose edges it can count.
    pub clock_port: u16,
    pub clock_pin: u8,
}

const DIVIDERS_01: [u16; 8] = [0, 1, 8, 64, 256, 1024, 0, 0];

const NO_COMPARE: CompareConfig = CompareConfig {
    ocr: 0,
    interrupt: 0,
    flag: 0,
    enable: 0,
    port: 0,
    pin: 0,
};

const fn compare(ocr: u16, interrupt: u8, bit: u8, port: u16, pin: u8) -> CompareConfig {
    CompareConfig {
        ocr,
        interrupt,
        flag: bit,
        enable: bit,
        port,
        pin,
    }
}

/// Timer 0 of an `ATmega328P`.
pub const TIMER_0: TimerConfig = TimerConfig {
    wide: false,
    dividers: DIVIDERS_01,
    compare: [
        compare(0x47, 0x1c, 2, PORT_D.port, 6),
        compare(0x48, 0x1e, 4, PORT_D.port, 5),
        NO_COMPARE,
    ],
    overflow_interrupt: 0x20,
    overflow_flag: 1,
    overflow_enable: 1,
    tifr: 0x35,
    icr: 0,
    tcnt: 0x46,
    tccra: 0x44,
    tccrb: 0x45,
    tccrc: 0,
    timsk: 0x6e,
    clock_port: PORT_D.port,
    clock_pin: 4,
};

/// Timer 1 of an `ATmega328P`.
pub const TIMER_1: TimerConfig = TimerConfig {
    wide: true,
    compare: [
        compare(0x88, 0x16, 2, PORT_B.port, 1),
        compare(0x8a, 0x18, 4, PORT_B.port, 2),
        NO_COMPARE,
    ],
    overflow_interrupt: 0x1a,
    tifr: 0x36,
    icr: 0x86,
    tcnt: 0x84,
    tccra: 0x80,
    tccrb: 0x81,
    tccrc: 0x82,
    timsk: 0x6f,
    clock_pin: 5,
    ..TIMER_0
};

/// Timer 2 of an `ATmega328P`.
pub const TIMER_2: TimerConfig = TimerConfig {
    dividers: [0, 1, 8, 32, 64, 128, 256, 1024],
    compare: [
        compare(0xb3, 0x0e, 2, PORT_B.port, 3),
        compare(0xb4, 0x10, 4, PORT_D.port, 3),
        NO_COMPARE,
    ],
    overflow_interrupt: 0x12,
    tifr: 0x37,
    tcnt: 0xb2,
    tccra: 0xb0,
    tccrb: 0xb1,
    timsk: 0x70,
    clock_port: 0,
    clock_pin: 0,
    ..TIMER_0
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Normal,
    PhaseCorrect,
    Ctc,
    Fast,
    PhaseAndFrequencyCorrect,
    Reserved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Top {
    Fixed(u16),
    Ocra,
    Icr,
}

/// When the buffered compare values are taken over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OcrUpdate {
    Immediate,
    Top,
    Bottom,
}

/// When the overflow flag is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overflow {
    Max,
    Top,
    Bottom,
}

/// A line of the table of waveform generation modes.
#[derive(Clone, Copy, Debug)]
struct Waveform {
    mode: Mode,
    top: Top,
    ocr_update: OcrUpdate,
    overflow: Overflow,
    /// "Toggle on match" works for unit A, although this is a PWM mode.
    toggle: bool,
}

const fn normal(max: u16) -> Waveform {
    Waveform {
        mode: Mode::Normal,
        top: Top::Fixed(max),
        ocr_update: OcrUpdate::Immediate,
        overflow: Overflow::Max,
        toggle: false,
    }
}

const fn reserved(max: u16) -> Waveform {
    Waveform {
        mode: Mode::Reserved,
        ..normal(max)
    }
}

const fn ctc(top: Top) -> Waveform {
    Waveform {
        mode: Mode::Ctc,
        top,
        ..normal(0)
    }
}

const fn fast(top: Top, overflow: Overflow, toggle: bool) -> Waveform {
    Waveform {
        mode: Mode::Fast,
        top,
        ocr_update: OcrUpdate::Bottom,
        overflow,
        toggle,
    }
}

const fn phase(top: Top, toggle: bool) -> Waveform {
    Waveform {
        mode: Mode::PhaseCorrect,
        top,
        ocr_update: OcrUpdate::Top,
        overflow: Overflow::Bottom,
        toggle,
    }
}

const fn phase_and_frequency(top: Top, toggle: bool) -> Waveform {
    Waveform {
        mode: Mode::PhaseAndFrequencyCorrect,
        ocr_update: OcrUpdate::Bottom,
        ..phase(top, toggle)
    }
}

const WAVEFORMS_8: [Waveform; 8] = [
    normal(0xff),
    phase(Top::Fixed(0xff), false),
    ctc(Top::Ocra),
    fast(Top::Fixed(0xff), Overflow::Max, false),
    reserved(0xff),
    phase(Top::Ocra, true),
    reserved(0xff),
    fast(Top::Ocra, Overflow::Top, true),
];

/// Table 16-4 in the datasheet.
const WAVEFORMS_16: [Waveform; 16] = [
    normal(0xffff),
    phase(Top::Fixed(0xff), false),
    phase(Top::Fixed(0x1ff), false),
    phase(Top::Fixed(0x3ff), false),
    ctc(Top::Ocra),
    fast(Top::Fixed(0xff), Overflow::Top, false),
    fast(Top::Fixed(0x1ff), Overflow::Top, false),
    fast(Top::Fixed(0x3ff), Overflow::Top, false),
    phase_and_frequency(Top::Icr, false),
    phase_and_frequency(Top::Ocra, true),
    phase(Top::Icr, false),
    phase(Top::Ocra, true),
    ctc(Top::Icr),
    reserved(0xffff),
    fast(Top::Icr, Overflow::Top, true),
    fast(Top::Ocra, Overflow::Top, true),
];

/// The bits that force a compare, by unit.
const FORCE: [u8; 3] = [0x80, 0x40, 0x20];

/// More steps than a counter can take to come between 0 and its top and to go up and down once.
const MANY_STEPS: u64 = 1 << 18;

/// The registers whose writing has an effect. For 16-bit registers these are the low bytes; `CompareHigh`
/// and `High` are high bytes, which wait for their low byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerRegister {
    Counter,
    Compare(u8),
    CompareHigh,
    Capture,
    High,
    ControlA,
    ControlB,
    ControlC,
    Flags,
    Mask,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "they are independent, as in avr8js"
)]
#[derive(Clone, Debug)]
pub struct Timer {
    config: TimerConfig,
    index: u8,
    /// The cycle of the last step.
    last_cycle: u64,
    ocr: [u16; 3],
    /// Written, but not yet in use.
    next_ocr: [u16; 3],
    icr: u16,
    waveform: Waveform,
    tcnt: u16,
    tcnt_next: u16,
    /// The compare output modes that are in effect.
    com: [u8; 3],
    tcnt_updated: bool,
    update_divider: bool,
    counting_up: bool,
    divider: u16,
    clock_port: Option<u8>,
    clock_rising: bool,
    /// The TEMP register through which 16-bit registers are accessed.
    high_byte: u8,
    /// TIFR and TIMSK when the event was put at its place.
    seen: [u8; 2],
    /// The cycle of the next step that shows, if there is no write to TCNT or CS to take over first; then 0.
    due: u64,
}

impl Timer {
    pub(crate) fn new(config: TimerConfig, index: u8, cpu: &mut Cpu, ports: &mut Ports) -> Timer {
        let mut timer = Timer {
            config,
            index,
            last_cycle: 0,
            ocr: [0; 3],
            next_ocr: [0; 3],
            icr: 0,
            waveform: normal(0),
            tcnt: 0,
            tcnt_next: 0,
            com: [0; 3],
            tcnt_updated: false,
            update_divider: false,
            counting_up: true,
            divider: 0,
            clock_port: None,
            clock_rising: false,
            high_byte: 0,
            seen: [0; 2],
            due: 0,
        };
        timer.update_waveform(cpu, ports);
        timer
    }

    pub fn config(&self) -> &TimerConfig {
        &self.config
    }

    /// What TCNT shows now, without the effects of reading it.
    pub fn counter(&self, cpu: &Cpu) -> u16 {
        if self.tcnt_updated {
            return self.tcnt_next;
        }
        let steps = self.steps_until(cpu.cycles);
        self.position_after(steps, self.top()).0
    }

    /// Whole steps from the last one to `cycle`.
    fn steps_until(&self, cycle: u64) -> u64 {
        let elapsed = cycle.saturating_sub(self.last_cycle);
        elapsed.checked_div(u64::from(self.divider)).unwrap_or(0)
    }

    /// The counter after `steps`, and whether it counts up then.
    fn position_after(&self, steps: u64, top: u16) -> (u16, bool) {
        let (now, up) = (self.tcnt, self.counting_up);
        if steps == 0 {
            return (now, up); // which may be above the top
        }
        let (from, to) = (u64::from(now), u64::from(top));
        if up && steps < to.saturating_sub(from) {
            return (now + steps as u16, up); // the usual case, without a division
        }
        if !self.is_phase() {
            return (((from + steps % (to + 1)) % (to + 1)) as u16, up);
        }
        if now == 0 && top == 0 {
            return (now, up);
        }
        // Only at the top it turns down and only at 0 up. If it is already there or beyond, it goes on.
        let steps_16 = steps as u16;
        if up && now >= top {
            return (now.wrapping_add(steps_16) & self.max(), true);
        }
        if !up && now == 0 {
            return (now.wrapping_sub(steps_16) & self.max(), false);
        }
        if !up && steps < from {
            return (now - steps_16, false);
        }
        if top == 0 {
            return (steps_16.wrapping_sub(now) & self.max(), true);
        }
        // Up and down again are a circle that begins at 0.
        let circle = 2 * to;
        let place = if up {
            from + steps % circle
        } else {
            steps - from
        } % circle;
        if place < to {
            (place as u16, true)
        } else {
            ((circle - place) as u16, false)
        }
    }

    fn max(&self) -> u16 {
        if self.config.wide {
            0xffff
        } else {
            0xff
        }
    }

    fn top(&self) -> u16 {
        match self.waveform.top {
            Top::Fixed(top) => top,
            Top::Ocra => self.ocr[0],
            Top::Icr => self.icr,
        }
    }

    fn is_phase(&self) -> bool {
        matches!(
            self.waveform.mode,
            Mode::PhaseCorrect | Mode::PhaseAndFrequencyCorrect
        )
    }

    fn overflow_interrupt(&self) -> Interrupt {
        let c = &self.config;
        Interrupt::new(
            c.overflow_interrupt,
            (c.tifr, c.overflow_flag),
            (c.timsk, c.overflow_enable),
        )
    }

    fn compare_interrupt(&self, unit: usize) -> Interrupt {
        let c = &self.config;
        let u = &c.compare[unit];
        Interrupt::new(u.interrupt, (c.tifr, u.flag), (c.timsk, u.enable))
    }

    /// Overflow, A and B: avr8js leaves C out where the registers are written.
    fn interrupts(&self) -> [Interrupt; 3] {
        [
            self.overflow_interrupt(),
            self.compare_interrupt(0),
            self.compare_interrupt(1),
        ]
    }

    fn has(&self, unit: usize) -> bool {
        unit < 2 || self.config.compare[unit].ocr != 0
    }

    // The registers

    pub(crate) fn read_tcnt(&mut self, cpu: &mut Cpu, ports: &mut Ports) -> u8 {
        if self.due > cpu.cycles && !self.is_mistaken(cpu) {
            // Nothing shows until now, and what comes next keeps its cycle.
            self.catch_up(cpu.cycles);
        } else {
            self.count(cpu, ports, false);
        }
        let [low, high] = self.tcnt.to_le_bytes();
        let address = usize::from(self.config.tcnt);
        if self.config.wide {
            cpu.data[address + 1] = high;
        }
        cpu.data[address] = low;
        low
    }

    fn wide_value(&self, low: u8) -> u16 {
        u16::from_le_bytes([low, self.high_byte])
    }

    pub(crate) fn write(
        &mut self,
        cpu: &mut Cpu,
        ports: &mut Ports,
        (register, address): (TimerRegister, u16),
        mut value: u8,
    ) {
        let slot = usize::from(address);
        self.catch_up(cpu.boundary);
        match register {
            TimerRegister::Counter => {
                self.tcnt_next = self.wide_value(value);
                self.counting_up = true;
                self.tcnt_updated = true;
                cpu.update_event(Event::Timer(self.index), 0);
                if self.divider != 0 {
                    self.match_compare(cpu, ports, self.tcnt_next, self.tcnt_next);
                }
            }
            TimerRegister::Compare(unit) => {
                let unit = usize::from(unit);
                self.next_ocr[unit] = self.wide_value(value);
                if self.waveform.ocr_update == OcrUpdate::Immediate {
                    self.ocr[unit] = self.next_ocr[unit];
                }
            }
            TimerRegister::CompareHigh => {
                // Only bits below the top can be written.
                let top = match self.waveform.top {
                    Top::Fixed(top) => top,
                    Top::Ocra | Top::Icr => 0xffff,
                };
                value &= (top >> 8) as u8;
                self.high_byte = value;
            }
            TimerRegister::Capture => self.icr = self.wide_value(value),
            TimerRegister::High => self.high_byte = value,
            TimerRegister::ControlA => {
                cpu.data[slot] = value;
                self.update_waveform(cpu, ports);
            }
            TimerRegister::ControlB => {
                if self.config.tccrc == 0 {
                    self.force_compare(cpu, ports, value);
                    value &= !(FORCE[0] | FORCE[1]);
                }
                cpu.data[slot] = value;
                self.update_divider = true;
                cpu.clear_event(Event::Timer(self.index));
                cpu.add_event(Event::Timer(self.index), 0);
                self.update_waveform(cpu, ports);
            }
            TimerRegister::ControlC => self.force_compare(cpu, ports, value),
            TimerRegister::Flags => {
                // The value is stored before the flags are cleared. So flags that are not written as one
                // are lost: avr8js does it like that.
                cpu.data[slot] = value;
                for interrupt in self.interrupts() {
                    cpu.clear_interrupt_by_flag(interrupt, value);
                }
                cpu.look_at_timers(); // on some chips they share this register and the next one
                return;
            }
            TimerRegister::Mask => {
                for interrupt in self.interrupts() {
                    cpu.update_interrupt_enable(interrupt, value);
                }
                cpu.look_at_timers();
            }
        }
        cpu.data[slot] = value;
        self.schedule(cpu);
    }

    fn update_waveform(&mut self, cpu: &mut Cpu, ports: &mut Ports) {
        let [a, b] = [self.config.tccra, self.config.tccrb].map(|r| cpu.data[usize::from(r)]);
        self.waveform = if self.config.wide {
            WAVEFORMS_16[usize::from((b & 0x18) >> 1 | a & 3)]
        } else {
            WAVEFORMS_8[usize::from((b & 0x08) >> 1 | a & 3)]
        };
        if self.waveform.ocr_update == OcrUpdate::Immediate {
            self.ocr = self.next_ocr; // no buffer in this mode: what is read is what is compared
        }
        let pwm = self.is_phase() || self.waveform.mode == Mode::Fast;
        for unit in 0..3 {
            if !self.has(unit) {
                continue;
            }
            let mut com = a >> (6 - 2 * unit) & 3;
            // Toggling is reserved in PWM modes, except for unit A in some.
            if com == 1 && pwm && !(unit == 0 && self.waveform.toggle) {
                com = 0;
            }
            let old = std::mem::replace(&mut self.com[unit], com);
            if (old != 0) != (com != 0) {
                let mode = if com == 0 {
                    PinOverride::None
                } else {
                    PinOverride::Enable
                };
                self.set_pin(cpu, ports, unit, mode);
            }
        }
    }

    // Counting

    /// The event [`Event::Timer`]: a step is due.
    pub(crate) fn step(&mut self, cpu: &mut Cpu, ports: &mut Ports) {
        self.count(cpu, ports, false);
    }

    /// An edge on the pin that clocks the timer.
    pub(crate) fn clock_edge(&mut self, cpu: &mut Cpu, ports: &mut Ports, rising: bool) {
        if rising == self.clock_rising {
            self.count(cpu, ports, true);
        }
    }

    /// Whether flags or interrupt enables are others than the timer thinks.
    pub(crate) fn is_mistaken(&self, cpu: &Cpu) -> bool {
        self.seen != self.flags_and_enables(cpu)
    }

    fn flags_and_enables(&self, cpu: &Cpu) -> [u8; 2] {
        [self.config.tifr, self.config.timsk].map(|r| cpu.data[usize::from(r)])
    }

    /// Flags or interrupt enables may have changed: the next step that shows can be another one.
    pub(crate) fn look_again(&mut self, cpu: &mut Cpu) {
        self.catch_up(cpu.boundary);
        self.schedule(cpu);
    }

    /// If the event is due: moves it to the first step since the last tick.
    pub(crate) fn move_to_first_step(&mut self, cpu: &mut Cpu) {
        if self.tcnt_updated || self.update_divider {
            return; // it is there
        }
        if cpu
            .timer_due(self.index)
            .is_some_and(|due| due <= cpu.cycles)
        {
            self.catch_up(cpu.boundary);
            let first = self.last_cycle.saturating_add(u64::from(self.divider));
            cpu.schedule_timer(self.index, first);
        }
    }

    /// Makes up for the steps until `cycle`, that of the last tick or another one before the next step that
    /// shows. So none of them does.
    fn catch_up(&mut self, cycle: u64) {
        // After a write to TCNT or CS the event comes in the next cycle and has to see all the steps.
        if self.tcnt_updated || self.update_divider {
            return;
        }
        let steps = self.steps_until(cycle);
        self.last_cycle += steps * u64::from(self.divider);
        (self.tcnt, self.counting_up) = self.position_after(steps, self.top());
    }

    /// Makes the steps since the last tick, with all their effects.
    fn count(&mut self, cpu: &mut Cpu, ports: &mut Ports, external: bool) {
        self.catch_up(cpu.boundary);
        let steps = if external {
            1
        } else {
            self.steps_until(cpu.cycles)
        };
        if steps > 0 {
            let cycles = steps * u64::from(self.divider);
            self.last_cycle = self.last_cycle.saturating_add(cycles);
            self.advance(cpu, ports, steps);
        }
        if self.tcnt_updated {
            self.tcnt = self.tcnt_next;
            self.tcnt_updated = false;
            let update = match self.waveform.ocr_update {
                OcrUpdate::Immediate => false,
                OcrUpdate::Top => self.tcnt == self.top(),
                OcrUpdate::Bottom => self.tcnt == 0,
            };
            if update {
                self.ocr = self.next_ocr;
            }
        }
        if self.update_divider {
            self.select_clock(cpu, ports);
        }
        self.schedule(cpu);
    }

    /// Puts the event at the next step that shows. A timer that runs always has one, in the last cycle of
    /// all if nothing will show.
    fn schedule(&mut self, cpu: &mut Cpu) {
        self.seen = self.flags_and_enables(cpu);
        self.due = 0;
        if self.tcnt_updated || self.update_divider {
            return; // it comes in the next cycle
        }
        if self.divider == 0 {
            cpu.clear_event(Event::Timer(self.index));
            return;
        }
        self.due = self.next_visible_cycle();
        cpu.schedule_timer(self.index, self.due);
    }

    /// The cycle of the next step that shows, the last of all if none will.
    fn next_visible_cycle(&self) -> u64 {
        let steps = self.next_visible_step();
        let cycles = steps.map_or(u64::MAX, |n| u64::from(n) * u64::from(self.divider));
        self.last_cycle.saturating_add(cycles)
    }

    /// When something will show next, whatever a host has written to the data since the last tick.
    pub(crate) fn next_due(&self, cpu: &Cpu) -> Option<u64> {
        if self.tcnt_updated || self.update_divider || self.divider == 0 {
            return cpu.timer_due(self.index);
        }
        let mut timer = self.clone();
        timer.seen = timer.flags_and_enables(cpu);
        timer.catch_up(cpu.boundary);
        Some(timer.next_visible_cycle()).filter(|&due| due != u64::MAX)
    }

    /// How many steps it is to the next one that may show; never too many. `None` if none will.
    fn next_visible_step(&self) -> Option<u32> {
        let [flags, enabled] = self.seen;
        // Setting a flag that is set changes nothing, unless it asks for an interrupt.
        let shows = |flag: u8, enable: u8| flags & flag == 0 || enabled & enable != 0;
        let overflow_shows = shows(self.config.overflow_flag, self.config.overflow_enable);
        let update = self.ocr != self.next_ocr;
        let (now, top) = (u32::from(self.tcnt), u32::from(self.top()));
        let places = (0..3).filter_map(|unit| {
            let u = &self.config.compare[unit];
            let shows = self.has(unit) && (self.com[unit] != 0 || shows(u.flag, u.enable));
            shows.then_some(u32::from(self.ocr[unit]))
        });

        if self.is_phase() {
            let update_at_top = update && self.waveform.ocr_update == OcrUpdate::Top;
            let update_at_bottom = update && self.waveform.ocr_update == OcrUpdate::Bottom;
            if now == 0 && top == 0 {
                return update_at_top.then_some(1); // it stands still
            }
            let up = self.counting_up;
            if now > top || up && now == top || !up && now == 0 {
                return Some(1); // beyond its turning points; it is soon between them again
            }
            // Up and down again are a circle that begins at 0. It passes a compare value on both ways.
            let circle = 2 * top;
            let from = if up { now } else { circle - now };
            let turns = [
                update_at_top.then_some(top),
                (overflow_shows || update_at_bottom).then_some(circle),
            ];
            let places = places.filter(|&ocr| ocr <= top);
            let places = places.flat_map(|ocr| [ocr, circle - ocr]);
            let places = turns.into_iter().flatten().chain(places);
            let distance = |place| if place > from { 0 } else { circle } + place - from;
            return places.map(distance).min();
        }

        if now > top {
            return Some(1);
        }
        let around = top + 1 - now;
        let around_shows = self.waveform.mode == Mode::Fast && (self.com[0] | self.com[1]) != 0
            || self.waveform.ocr_update == OcrUpdate::Bottom && update
            || self.overflows_at_top() && overflow_shows;
        // It meets 0, and also what is above the top, when it starts again. If it stays at 0, never.
        let places = places.filter(|_| top != 0);
        let steps = places.map(|ocr| match ocr {
            _ if ocr > top => around,
            _ if ocr > now => ocr - now,
            _ => around + ocr,
        });
        steps.chain(around_shows.then_some(around)).min()
    }

    /// Whether it sets the overflow flag when it goes from the top to 0.
    fn overflows_at_top(&self) -> bool {
        self.waveform.overflow == Overflow::Top || self.top() == self.max()
    }

    /// CS has been written.
    fn select_clock(&mut self, cpu: &mut Cpu, ports: &mut Ports) {
        let select = cpu.data[usize::from(self.config.tccrb)] & 7;
        self.divider = self.config.dividers[usize::from(select)];
        self.last_cycle = if self.divider == 0 { 0 } else { cpu.cycles };
        self.update_divider = false;
        if self.config.clock_port != 0 && self.clock_port.is_none() {
            self.clock_port = ports.find(self.config.clock_port);
        }
        if let Some(port) = self.clock_port {
            let external = self.divider == 0 && select >= 6;
            let timer = external.then_some(self.index);
            ports.set_clock(port, self.config.clock_pin, timer);
            self.clock_rising = select == 7;
        }
    }

    fn advance(&mut self, cpu: &mut Cpu, ports: &mut Ports, steps: u64) {
        if self.is_phase() {
            self.advance_phase(cpu, ports, steps);
            return;
        }
        let old = self.tcnt;
        let top = self.top();
        let overflow = steps > u64::from(top.saturating_sub(old));
        // A write by the CPU has priority over counting.
        if !self.tcnt_updated {
            self.tcnt = self.position_after(steps, top).0;
            self.match_compare(cpu, ports, self.tcnt, old);
        }
        if !overflow {
            return;
        }
        if self.waveform.mode == Mode::Fast {
            for unit in 0..2 {
                self.compare_output(cpu, ports, unit, true);
            }
        }
        let overflows = self.overflows_at_top();
        if self.waveform.ocr_update == OcrUpdate::Bottom {
            self.ocr = self.next_ocr;
        }
        if overflows {
            cpu.set_interrupt_flag(self.overflow_interrupt());
        }
    }

    /// Up to the top and down again, from one turning point or compare value to the next.
    fn advance_phase(&mut self, cpu: &mut Cpu, ports: &mut Ports, mut steps: u64) {
        // The compare values of this moment count for all the steps.
        let (ocr, top) = (self.ocr, self.top());
        if self.tcnt == 0 && top == 0 {
            if self.waveform.ocr_update == OcrUpdate::Top {
                self.ocr = self.next_ocr;
            }
            return;
        }
        if self.tcnt_updated {
            return; // a write by the CPU has priority over counting
        }
        // Two rounds bring everything back to where it was. If a host goes forward by far more than an
        // instruction takes, pairs of rounds are left out.
        if let Some(rest) = steps.checked_sub(MANY_STEPS) {
            steps = MANY_STEPS + rest % (4 * u64::from(top.max(1)));
        }
        while steps > 0 {
            let (now, up) = (self.tcnt, self.counting_up);
            let units = (0..3).filter(|&unit| self.has(unit));
            let places = units.map(|unit| ocr[unit]);
            let turn = if up { top } else { 0 };
            let distances = places.chain([turn]).filter_map(|place| {
                let distance = if up {
                    place.checked_sub(now)
                } else {
                    now.checked_sub(place)
                };
                distance.filter(|&distance| distance != 0)
            });
            let next = distances.min().filter(|&next| u64::from(next) <= steps);
            let Some(next) = next else {
                // No turn before the end.
                let steps = steps as u16;
                self.tcnt = self.max()
                    & if up {
                        now.wrapping_add(steps)
                    } else {
                        now.wrapping_sub(steps)
                    };
                return;
            };
            steps -= u64::from(next);
            self.tcnt = if up { now + next } else { now - next };
            if self.tcnt == turn {
                self.counting_up = !up;
                if !up {
                    cpu.set_interrupt_flag(self.overflow_interrupt());
                }
                let update = if up {
                    OcrUpdate::Top
                } else {
                    OcrUpdate::Bottom
                };
                if self.waveform.ocr_update == update {
                    self.ocr = self.next_ocr;
                }
            }
            for (unit, &ocr) in ocr.iter().enumerate() {
                if self.has(unit) && self.tcnt == ocr {
                    cpu.set_interrupt_flag(self.compare_interrupt(unit));
                    self.compare_output(cpu, ports, unit, false);
                }
            }
        }
    }

    /// The counter went from `old` to `value`, perhaps over the top: which compare units did it meet?
    fn match_compare(&mut self, cpu: &mut Cpu, ports: &mut Ports, value: u16, old: u16) {
        let overflow = old > value;
        for unit in 0..3 {
            let ocr = self.ocr[unit];
            let met = (old < ocr || overflow) && value >= ocr || old < ocr && overflow;
            if self.has(unit) && met {
                cpu.set_interrupt_flag(self.compare_interrupt(unit));
                self.compare_output(cpu, ports, unit, false);
            }
        }
    }

    // Pins

    fn force_compare(&mut self, cpu: &mut Cpu, ports: &mut Ports, value: u8) {
        if self.is_phase() || self.waveform.mode == Mode::Fast {
            return;
        }
        for (unit, force) in FORCE.into_iter().enumerate() {
            let exists = unit < 2 || self.config.compare[unit].port != 0;
            if exists && value & force != 0 {
                self.change_output(cpu, ports, unit, false);
            }
        }
    }

    /// The unit met the counter, or (`bottom`) the counter started again from 0.
    fn compare_output(&mut self, cpu: &mut Cpu, ports: &mut Ports, unit: usize, bottom: bool) {
        if self.com[unit] != 0 {
            self.change_output(cpu, ports, unit, bottom);
        }
    }

    fn change_output(&mut self, cpu: &mut Cpu, ports: &mut Ports, unit: usize, bottom: bool) {
        let com = self.com[unit];
        let inverting = com == 3;
        let level = |high: bool| {
            if high {
                PinOverride::Set
            } else {
                PinOverride::Clear
            }
        };
        let mode = match self.waveform.mode {
            Mode::Normal | Mode::Ctc => match com {
                1 => PinOverride::Toggle,
                2 => PinOverride::Clear,
                3 => PinOverride::Set,
                _ => PinOverride::Enable,
            },
            Mode::Fast if com == 1 && bottom => return,
            Mode::Reserved => return,
            _ if com == 1 => PinOverride::Toggle,
            Mode::Fast => level(inverting != bottom),
            Mode::PhaseCorrect | Mode::PhaseAndFrequencyCorrect => {
                level(self.counting_up == inverting)
            }
        };
        self.set_pin(cpu, ports, unit, mode);
    }

    fn set_pin(&self, cpu: &mut Cpu, ports: &mut Ports, unit: usize, mode: PinOverride) {
        let CompareConfig { port, pin, .. } = self.config.compare[unit];
        ports.override_pin(cpu, port, pin, mode);
    }
}
