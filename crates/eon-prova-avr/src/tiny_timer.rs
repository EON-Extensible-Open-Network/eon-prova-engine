// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! Timer/counter 1 of the `ATtiny25`, `ATtiny45` and `ATtiny85`.

use crate::cpu::{Cpu, Event};
use crate::gpio::{PinOverride, Ports};
use crate::hooks::WriteHook;
use crate::interrupt::Interrupt;

#[derive(Clone, Copy, Debug)]
pub struct TinyTimerConfig {
    pub tccr1: u16,
    pub gtccr: u16,
    pub tcnt1: u16,
    pub ocr1a: u16,
    pub ocr1b: u16,
    pub ocr1c: u16,
    pub tifr: u16,
    pub timsk: u16,
    pub overflow_interrupt: u8,
    pub compare_a_interrupt: u8,
    pub compare_b_interrupt: u8,
    /// The bits of the flags in TIFR and of the interrupt enables in TIMSK, which have the same places.
    pub overflow: u8,
    pub compare_a: u8,
    pub compare_b: u8,
    /// PORT register of its pins.
    pub port: u16,
    pub pin_a: u8,
    pub pin_b: u8,
}

/// The one of an `ATtiny85`.
pub const TINY_TIMER_1: TinyTimerConfig = TinyTimerConfig {
    tccr1: 0x50,
    gtccr: 0x4c,
    tcnt1: 0x4f,
    ocr1a: 0x4e,
    ocr1b: 0x4b,
    ocr1c: 0x4d,
    tifr: 0x58,
    timsk: 0x59,
    overflow_interrupt: 0x04,
    compare_a_interrupt: 0x03,
    compare_b_interrupt: 0x09,
    overflow: 1 << 2,
    compare_a: 1 << 6,
    compare_b: 1 << 5,
    port: 0x38,
    pin_a: 1,
    pin_b: 4,
};

const CTC1: u8 = 1 << 7; // TCCR1, like the following ones
const PWM1A: u8 = 1 << 6;
const CS: u8 = 0x0f;
const PWM1B: u8 = 1 << 6; // GTCCR, like the following ones
const FOC1B: u8 = 1 << 3;
const FOC1A: u8 = 1 << 2;
const PSR1: u8 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TinyTimerRegister {
    Counter,
    CompareA,
    CompareB,
    CompareC,
    Control,
    /// GTCCR, TIFR and TIMSK are shared with timer 0.
    General,
    Flags,
    Mask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    A,
    B,
}

/// What wrote to the shared registers before this timer was added.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SharedHooks {
    pub general: WriteHook,
    pub flags: WriteHook,
    pub mask: WriteHook,
}

#[derive(Clone, Debug)]
pub struct TinyTimer {
    config: TinyTimerConfig,
    pub(crate) shared: SharedHooks,
    /// The cycle of the last step.
    last_cycle: u64,
    tcnt: u8,
    tcnt_next: u8,
    tcnt_updated: bool,
    ocr_a: u8,
    ocr_b: u8,
    ocr_c: u8,
    divider: u16,
    update_divider: bool,
    counting_up: bool,
}

impl TinyTimer {
    pub(crate) fn new(config: TinyTimerConfig, shared: SharedHooks) -> TinyTimer {
        TinyTimer {
            config,
            shared,
            last_cycle: 0,
            tcnt: 0,
            tcnt_next: 0,
            tcnt_updated: false,
            ocr_a: 0,
            ocr_b: 0,
            ocr_c: 0,
            divider: 0,
            update_divider: false,
            counting_up: true,
        }
    }

    pub fn config(&self) -> &TinyTimerConfig {
        &self.config
    }

    fn interrupt(&self, address: u8, bit: u8) -> Interrupt {
        Interrupt::new(address, (self.config.tifr, bit), (self.config.timsk, bit))
    }

    fn overflow(&self) -> Interrupt {
        self.interrupt(self.config.overflow_interrupt, self.config.overflow)
    }

    fn compare(&self, unit: Unit) -> Interrupt {
        match unit {
            Unit::A => self.interrupt(self.config.compare_a_interrupt, self.config.compare_a),
            Unit::B => self.interrupt(self.config.compare_b_interrupt, self.config.compare_b),
        }
    }

    // The registers

    pub(crate) fn read_tcnt(&mut self, cpu: &mut Cpu, ports: &mut Ports) -> u8 {
        self.count(cpu, ports, false);
        cpu.data[usize::from(self.config.tcnt1)] = self.tcnt;
        self.tcnt
    }

    /// The registers that only this timer has.
    pub(crate) fn write(
        &mut self,
        cpu: &mut Cpu,
        ports: &mut Ports,
        (register, address): (TinyTimerRegister, u16),
        value: u8,
    ) {
        match register {
            TinyTimerRegister::Counter => {
                self.tcnt_next = value;
                self.counting_up = true;
                self.tcnt_updated = true;
                cpu.update_event(Event::TinyTimer, 0);
                if self.divider != 0 {
                    self.match_compare(cpu, ports, value, value);
                }
            }
            TinyTimerRegister::CompareA => self.ocr_a = value,
            TinyTimerRegister::CompareB => self.ocr_b = value,
            TinyTimerRegister::CompareC => self.ocr_c = value,
            TinyTimerRegister::Control => {
                cpu.data[usize::from(address)] = value;
                self.update_divider = true;
                cpu.clear_event(Event::TinyTimer);
                cpu.add_event(Event::TinyTimer, 0);
                self.update_pins(cpu, ports);
                return;
            }
            TinyTimerRegister::General | TinyTimerRegister::Flags | TinyTimerRegister::Mask => {}
        }
        cpu.data[usize::from(address)] = value;
    }

    /// GTCCR, before it is stored. What is left to store.
    pub(crate) fn strobe(&mut self, cpu: &mut Cpu, ports: &mut Ports, value: u8) -> u8 {
        if value & FOC1A != 0 {
            self.force_compare(cpu, ports, Unit::A);
        }
        if value & FOC1B != 0 {
            self.force_compare(cpu, ports, Unit::B);
        }
        if value & PSR1 != 0 {
            self.last_cycle = cpu.cycles;
        }
        value & !(FOC1A | FOC1B | PSR1)
    }

    /// TIFR.
    pub(crate) fn clear_flags(&self, cpu: &mut Cpu, value: u8) {
        cpu.clear_interrupt_by_flag(self.overflow(), value);
        cpu.clear_interrupt_by_flag(self.compare(Unit::A), value);
        cpu.clear_interrupt_by_flag(self.compare(Unit::B), value);
    }

    /// TIMSK.
    pub(crate) fn enable_interrupts(&self, cpu: &mut Cpu, value: u8) {
        cpu.update_interrupt_enable(self.overflow(), value);
        cpu.update_interrupt_enable(self.compare(Unit::A), value);
        cpu.update_interrupt_enable(self.compare(Unit::B), value);
    }

    fn pwm(&self, cpu: &Cpu, unit: Unit) -> bool {
        match unit {
            Unit::A => cpu.data[usize::from(self.config.tccr1)] & PWM1A != 0,
            Unit::B => cpu.data[usize::from(self.config.gtccr)] & PWM1B != 0,
        }
    }

    /// The compare output mode.
    fn com(&self, cpu: &Cpu, unit: Unit) -> u8 {
        let register = match unit {
            Unit::A => self.config.tccr1,
            Unit::B => self.config.gtccr,
        };
        cpu.data[usize::from(register)] >> 4 & 3
    }

    // Counting

    /// One step, scheduled by the last one.
    pub(crate) fn step(&mut self, cpu: &mut Cpu, ports: &mut Ports) {
        self.count(cpu, ports, true);
    }

    fn count(&mut self, cpu: &mut Cpu, ports: &mut Ports, reschedule: bool) {
        let divider = u64::from(self.divider);
        let delta = cpu.cycles.saturating_sub(self.last_cycle);
        if divider != 0 && delta >= divider {
            let steps = delta / divider;
            self.last_cycle += steps * divider;
            let ctc = cpu.data[usize::from(self.config.tccr1)] & CTC1 != 0;
            let pwm = self.pwm(cpu, Unit::A) || self.pwm(cpu, Unit::B);
            let top = if ctc || pwm { self.ocr_c } else { 0xff };
            if pwm && !ctc {
                let value = self.count_up_and_down(cpu, ports, top, steps);
                if !self.tcnt_updated {
                    self.tcnt = value;
                }
            } else {
                let old = self.tcnt;
                let sum = u64::from(old) + steps;
                if !self.tcnt_updated {
                    self.tcnt = (sum % (u64::from(top) + 1)) as u8;
                    self.match_compare(cpu, ports, self.tcnt, old);
                }
                if sum > u64::from(top) {
                    cpu.set_interrupt_flag(self.overflow());
                }
            }
        }
        if self.tcnt_updated {
            self.tcnt = self.tcnt_next;
            self.tcnt_updated = false;
        }
        if self.update_divider {
            let select = cpu.data[usize::from(self.config.tccr1)] & CS;
            self.divider = (1 << select) >> 1;
            self.last_cycle = if select == 0 { 0 } else { cpu.cycles };
            self.update_divider = false;
            if select != 0 {
                cpu.add_event(Event::TinyTimer, u64::from(self.divider));
            }
        } else if reschedule && divider != 0 {
            let due = self.last_cycle + divider;
            cpu.add_event(Event::TinyTimer, due.saturating_sub(cpu.cycles));
        }
    }

    /// Phase correct PWM. The new value of the counter.
    fn count_up_and_down(&mut self, cpu: &mut Cpu, ports: &mut Ports, top: u8, steps: u64) -> u8 {
        let mut value = self.tcnt;
        for _ in 0..steps {
            if self.counting_up {
                value = value.saturating_add(1);
                if value >= top {
                    value = top;
                    self.counting_up = false;
                }
            } else {
                value = value.saturating_sub(1);
                if value == 0 {
                    self.counting_up = true;
                    cpu.set_interrupt_flag(self.overflow());
                }
            }
            if !self.tcnt_updated {
                for (unit, ocr) in [(Unit::A, self.ocr_a), (Unit::B, self.ocr_b)] {
                    if value == ocr {
                        cpu.set_interrupt_flag(self.compare(unit));
                        self.pwm_output(cpu, ports, unit);
                    }
                }
            }
        }
        value
    }

    fn match_compare(&self, cpu: &mut Cpu, ports: &mut Ports, value: u8, old: u8) {
        let overflow = old > value;
        for (unit, ocr) in [(Unit::A, self.ocr_a), (Unit::B, self.ocr_b)] {
            if (old < ocr || overflow) && value >= ocr || old < ocr && overflow {
                cpu.set_interrupt_flag(self.compare(unit));
                self.force_compare(cpu, ports, unit);
            }
        }
    }

    // The pins

    /// The output of a compare match outside PWM.
    fn force_compare(&self, cpu: &mut Cpu, ports: &mut Ports, unit: Unit) {
        if self.pwm(cpu, unit) {
            return;
        }
        let mode = match self.com(cpu, unit) {
            1 => PinOverride::Toggle,
            2 => PinOverride::Clear,
            3 => PinOverride::Set,
            _ => return,
        };
        self.override_pin(cpu, ports, unit, mode);
    }

    fn pwm_output(&self, cpu: &mut Cpu, ports: &mut Ports, unit: Unit) {
        let com = self.com(cpu, unit);
        let mode = match com {
            0 => return,
            1 => PinOverride::Toggle,
            _ if self.counting_up == (com == 3) => PinOverride::Set,
            _ => PinOverride::Clear,
        };
        self.override_pin(cpu, ports, unit, mode);
    }

    pub(crate) fn update_pins(&self, cpu: &mut Cpu, ports: &mut Ports) {
        for unit in [Unit::A, Unit::B] {
            let mode = if self.com(cpu, unit) == 0 {
                PinOverride::None
            } else {
                PinOverride::Enable
            };
            self.override_pin(cpu, ports, unit, mode);
        }
    }

    fn override_pin(&self, cpu: &mut Cpu, ports: &mut Ports, unit: Unit, mode: PinOverride) {
        let pin = match unit {
            Unit::A => self.config.pin_a,
            Unit::B => self.config.pin_b,
        };
        ports.override_pin(cpu, self.config.port, pin, mode);
    }
}
