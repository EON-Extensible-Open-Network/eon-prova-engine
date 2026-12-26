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
const ADIF: u8 = 0x10;
const ADIE: u8 = 0x08;
const ADPS: u8 = 0x07;
const ADLAR: u8 = 0x20; // ADMUX: the result starts at the left
const MUX: u8 = 0x1f; // ADMUX
const REFS2: u8 = 0x08; // ADMUX
const MUX5: u8 = 0x08; // ADCSRB

/// Steps of the ADC clock that the first conversion takes after switching on, and every other one.
const FIRST_CONVERSION: u8 = 25;
const CONVERSION: u8 = 13;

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
        let register = usize::from(self.config.adcsra);
        if value & !cpu.data[register] & ADEN != 0 {
            self.conversion_cycles = FIRST_CONVERSION;
        }
        cpu.data[register] = value;
        cpu.update_interrupt_enable(self.interrupt(), value);
        if self.converting || value & ADSC == 0 {
            return;
        }
        if value & ADEN == 0 {
            // It gives 0 when it is switched off. avr8js' authors verified that on a chip.
            cpu.add_event(Event::AdcDone(0), self.sample_cycles(cpu));
            return;
        }
        let input = self.input(cpu);
        self.converting = true;
        self.result = self.convert(cpu, input);
        cpu.emit(Signal::AdcStarted(input));
        cpu.add_event(Event::AdcDone(self.result), self.sample_cycles(cpu));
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
            AdcInput::Constant { millivolts } => f64::from(millivolts) / 1000.0,
            AdcInput::Temperature => TEMPERATURE_VOLTS,
        };
        let steps = volts / self.reference_volts(cpu) * 1024.0;
        steps.floor().clamp(0.0, 1023.0) as u16
    }

    /// The result of the running conversion, 0 to 1023, instead of the one from `channel_values`.
    pub fn answer(&mut self, cpu: &mut Cpu, result: u16) {
        let result = result.min(1023);
        if self.converting && cpu.replace_event(Event::AdcDone(self.result), Event::AdcDone(result))
        {
            self.result = result;
        }
    }

    pub(crate) fn complete(&mut self, cpu: &mut Cpu, result: u16) {
        self.converting = false;
        self.conversion_cycles = CONVERSION;
        let left = cpu.data[usize::from(self.config.admux)] & ADLAR != 0;
        let [low, high] = (if left { result << 6 } else { result }).to_le_bytes();
        cpu.data[usize::from(self.config.adcl)] = low;
        cpu.data[usize::from(self.config.adch)] = high;
        cpu.clear_bits(self.config.adcsra, ADSC);
        cpu.set_interrupt_flag(self.interrupt());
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
