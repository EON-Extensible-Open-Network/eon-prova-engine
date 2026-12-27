// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

use crate::cpu::{Cpu, Event};
use crate::interrupt::Interrupt;
use crate::output::Signal;

/// What a conversion compares its input with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdcReference {
    Avcc,
    Aref,
    Internal1V1,
    Internal2V56,
    Reserved,
}

/// What a value of MUX selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdcInput {
    /// A channel, against ground.
    SingleEnded(u8),
    Differential {
        positive: u8,
        negative: u8,
        gain: u8,
    },
    Constant {
        millivolts: u16,
    },
    Temperature,
}

impl AdcInput {
    /// Volts of what is inside the chip; `None` for channels.
    pub fn inner_volts(self) -> Option<f64> {
        match self {
            AdcInput::Constant { millivolts } => Some(f64::from(millivolts) / 1000.0),
            AdcInput::Temperature => Some(TEMPERATURE_VOLTS),
            AdcInput::SingleEnded(_) | AdcInput::Differential { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AdcConfig {
    pub admux: u16,
    pub adcsra: u16,
    pub adcsrb: u16,
    pub adcl: u16,
    pub adch: u16,
    pub interrupt: u8,
    pub channels: u8,
    pub mux_mask: u8,
    /// By MUX. What is not in the list is ground.
    pub inputs: &'static [AdcInput],
    /// By REFS.
    pub references: &'static [AdcReference],
}

const GROUND: AdcInput = AdcInput::Constant { millivolts: 0 };

/// The one of an `ATmega328P`.
pub const ADC: AdcConfig = AdcConfig {
    admux: 0x7c,
    adcsra: 0x7a,
    adcsrb: 0x7b,
    adcl: 0x78,
    adch: 0x79,
    interrupt: 0x2a,
    channels: 8,
    mux_mask: 0xf,
    inputs: &[
        AdcInput::SingleEnded(0),
        AdcInput::SingleEnded(1),
        AdcInput::SingleEnded(2),
        AdcInput::SingleEnded(3),
        AdcInput::SingleEnded(4),
        AdcInput::SingleEnded(5),
        AdcInput::SingleEnded(6),
        AdcInput::SingleEnded(7),
        AdcInput::Temperature,
        GROUND,
        GROUND,
        GROUND,
        GROUND,
        GROUND,
        AdcInput::Constant { millivolts: 1100 },
        GROUND,
    ],
    references: &[
        AdcReference::Aref,
        AdcReference::Avcc,
        AdcReference::Reserved,
        AdcReference::Internal1V1,
    ],
};

const ADEN: u8 = 0x80; // ADCSRA, like the following ones
const ADSC: u8 = 0x40;
const ADATE: u8 = 0x20;
const ADIF: u8 = 0x10;
const ADIE: u8 = 0x08;
const ADPS: u8 = 0x07;
const ADLAR: u8 = 0x20; // ADMUX: the result starts at the left
const MUX: u8 = 0x1f; // ADMUX
const REFS2: u8 = 0x08; // ADMUX
const MUX5: u8 = 0x08; // ADCSRB
const ADTS: u8 = 0x07; // ADCSRB: what starts a conversion with ADATE; 0 is the end of the last one

/// Steps of the ADC clock that the first conversion takes after switching on, and every other one.
const FIRST_CONVERSION: u8 = 25;
const CONVERSION: u8 = 13;
/// Half steps from the start of a conversion until its input is held (DS 23.4, figures 23-4 and 23-5).
const FIRST_SAMPLE: u8 = 27;
const SAMPLE: u8 = 3;

/// What the temperature sensor gives at 25 °C.
const TEMPERATURE_VOLTS: f64 = 0.378_125;

#[derive(Clone, Debug)]
pub struct Adc {
    config: AdcConfig,
    /// The voltages of the channels.
    pub channel_values: Vec<f64>,
    pub avcc: f64,
    pub aref: f64,
    converting: bool,
    conversion_cycles: u8,
    /// What the running conversion will give.
    result: u16,
    turn: u8,
    /// When the running or last conversion holds its input and when it is over, in cycles.
    sample_at: u64,
    done_at: u64,
    /// ADCL has been read and ADCH has not.
    locked: bool,
}

impl Adc {
    pub(crate) fn new(config: AdcConfig) -> Adc {
        Adc {
            config,
            channel_values: vec![0.0; usize::from(config.channels)],
            avcc: 5.0,
            aref: 5.0,
            converting: false,
            conversion_cycles: FIRST_CONVERSION,
            result: 0,
            turn: 0,
            sample_at: 0,
            done_at: 0,
            locked: false,
        }
    }

    pub fn config(&self) -> &AdcConfig {
        &self.config
    }

    fn interrupt(&self) -> Interrupt {
        let register = self.config.adcsra;
        Interrupt::new(self.config.interrupt, (register, ADIF), (register, ADIE))
    }

    /// ADCSRA.
    pub(crate) fn write(&mut self, cpu: &mut Cpu, value: u8) {
        let register = self.config.adcsra;
        // A one clears the flag, a zero leaves it (DS 23.9.2).
        cpu.clear_interrupt_by_flag(self.interrupt(), value);
        let old = cpu.data[usize::from(register)];
        let on = value & ADEN != 0;
        if on && old & ADEN == 0 {
            self.conversion_cycles = FIRST_CONVERSION;
        }
        let mut stored = value & !ADIF | old & ADIF;
        if self.converting {
            if on {
                // It cannot be taken back.
                stored |= ADSC;
            } else {
                // Switching off ends it, and it gives nothing.
                cpu.clear_event(self.done(self.result));
                self.converting = false;
                stored &= !ADSC;
            }
        }
        cpu.data[usize::from(register)] = stored;
        cpu.update_interrupt_enable(self.interrupt(), stored);
        self.look_at_trigger(cpu);
        if self.converting || stored & ADSC == 0 {
            return;
        }
        if on {
            self.start(cpu, cpu.cycles);
        } else {
            // It gives 0 when it is switched off. avr8js' authors verified that on a chip.
            self.done_at = cpu.cycles + self.sample_cycles(cpu);
            cpu.add_event(Event::AdcOff, self.sample_cycles(cpu));
        }
    }

    /// ADCSRB.
    pub(crate) fn write_b(&mut self, cpu: &mut Cpu, value: u8) {
        cpu.data[usize::from(self.config.adcsrb)] = value;
        self.look_at_trigger(cpu);
    }

    /// Says so if something is to start conversions that does not do it here.
    fn look_at_trigger(&self, cpu: &mut Cpu) {
        let source = cpu.data[usize::from(self.config.adcsrb)] & ADTS;
        let auto = ADEN | ADATE;
        if source != 0 && cpu.data[usize::from(self.config.adcsra)] & auto == auto {
            cpu.emit(Signal::AdcTrigger(source));
        }
    }

    /// A conversion begins at the cycle `at`, which may be over.
    fn start(&mut self, cpu: &mut Cpu, at: u64) {
        let input = self.input(cpu);
        let half_steps = if self.conversion_cycles == FIRST_CONVERSION {
            FIRST_SAMPLE
        } else {
            SAMPLE
        };
        self.sample_at = at + u64::from(half_steps) * u64::from(self.prescaler(cpu)) / 2;
        self.converting = true;
        self.result = self.convert(cpu, input);
        cpu.emit(Signal::AdcStarted(input));
        self.done_at = at + self.sample_cycles(cpu);
        let left = self.done_at.saturating_sub(cpu.cycles);
        self.turn = self.turn.wrapping_add(1);
        cpu.add_event(self.done(self.result), left);
    }

    fn done(&self, result: u16) -> Event {
        let turn = self.turn;
        Event::AdcDone { result, turn }
    }

    /// When the running conversion holds its input, in cycles of the chip: 1.5 steps of the ADC clock after
    /// its start, or 13.5 for the first one after switching on. As avr8js does it, `channel_values` are
    /// looked at when it starts; a host that knows them at this cycle gives [`Adc::answer`].
    pub fn sample_at(&self) -> Option<u64> {
        self.converting.then_some(self.sample_at)
    }

    /// ADCL and ADCH: a program that has read the low byte gets the high one of the same result.
    pub(crate) fn read(&mut self, cpu: &Cpu, address: u16) -> u8 {
        self.locked = address == self.config.adcl;
        cpu.data[usize::from(address)]
    }

    /// What the registers select now.
    pub fn input(&self, cpu: &Cpu) -> AdcInput {
        let mut mux = cpu.data[usize::from(self.config.admux)] & MUX;
        if cpu.data[usize::from(self.config.adcsrb)] & MUX5 != 0 {
            mux |= 0x20;
        }
        let input = self
            .config
            .inputs
            .get(usize::from(mux & self.config.mux_mask));
        input.copied().unwrap_or(GROUND)
    }

    fn convert(&self, cpu: &Cpu, input: AdcInput) -> u16 {
        let channel = |channel: u8| {
            let volts = self.channel_values.get(usize::from(channel));
            volts.copied().unwrap_or(0.0)
        };
        let volts = match input {
            AdcInput::SingleEnded(number) => channel(number),
            AdcInput::Differential {
                positive,
                negative,
                gain,
            } => f64::from(gain) * (channel(positive) - channel(negative)),
            AdcInput::Constant { .. } | AdcInput::Temperature => input.inner_volts().unwrap_or(0.0),
        };
        Adc::code(volts, self.reference_volts(cpu))
    }

    /// The result for these voltages above ground, 0 to 1023. Without a reference everything above 0 V is
    /// more than it.
    pub fn code(volts: f64, reference: f64) -> u16 {
        let steps = volts / reference * 1024.0;
        steps.floor().clamp(0.0, 1023.0) as u16
    }

    /// The result of the running conversion, 0 to 1023, instead of the one from `channel_values`.
    pub fn answer(&mut self, cpu: &mut Cpu, result: u16) {
        let result = result.min(1023);
        if self.converting && cpu.replace_event(self.done(self.result), self.done(result)) {
            self.result = result;
        }
    }

    pub(crate) fn complete(&mut self, cpu: &mut Cpu, result: u16) {
        self.converting = false;
        self.conversion_cycles = CONVERSION;
        // While the program is between ADCL and ADCH the result is lost, and the interrupt comes all the same.
        if !self.locked {
            let left = cpu.data[usize::from(self.config.admux)] & ADLAR != 0;
            let [low, high] = (if left { result << 6 } else { result }).to_le_bytes();
            cpu.data[usize::from(self.config.adcl)] = low;
            cpu.data[usize::from(self.config.adch)] = high;
        }
        cpu.set_interrupt_flag(self.interrupt());
        let auto = ADEN | ADATE;
        let runs_free = cpu.data[usize::from(self.config.adcsra)] & auto == auto
            && cpu.data[usize::from(self.config.adcsrb)] & ADTS == 0;
        if runs_free {
            // At the end of the last one, which the instruction under way may have hidden.
            self.start(cpu, self.done_at);
        } else {
            cpu.clear_bits(self.config.adcsra, ADSC);
        }
    }

    /// Clock cycles per step of the ADC clock.
    pub fn prescaler(&self, cpu: &Cpu) -> u8 {
        1 << (cpu.data[usize::from(self.config.adcsra)] & ADPS).max(1)
    }

    pub fn reference(&self, cpu: &Cpu) -> AdcReference {
        let admux = cpu.data[usize::from(self.config.admux)];
        let mut refs = admux >> 6;
        if self.config.references.len() > 4 && admux & REFS2 != 0 {
            refs |= 4;
        }
        let reference = self.config.references.get(usize::from(refs));
        reference.copied().unwrap_or(AdcReference::Reserved)
    }

    pub fn reference_volts(&self, cpu: &Cpu) -> f64 {
        match self.reference(cpu) {
            AdcReference::Avcc | AdcReference::Reserved => self.avcc,
            AdcReference::Aref => self.aref,
            AdcReference::Internal1V1 => 1.1,
            AdcReference::Internal2V56 => 2.56,
        }
    }

    /// Clock cycles that a conversion started now would take.
    pub fn sample_cycles(&self, cpu: &Cpu) -> u64 {
        u64::from(self.conversion_cycles) * u64::from(self.prescaler(cpu))
    }
}
