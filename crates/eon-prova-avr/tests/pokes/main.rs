// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Random reads and writes of the registers of two whole chips, with time, pins, serial bytes, SPI and
//! two-wire answers in between, do what they do in avr8js 0.21.1 with the corrections of `oracle/patches`.
//! `expected.txt` comes from `record.mjs` and has one hash per run over all data, PC, cycles, pins and
//! signals after every step. Of the signals of a step, all of the same cycle, only the order of the changes
//! of each pin counts. For more runs, record another file and name it in `EON_PROVA_POKES`.

use eon_prova_avr::{
    AdcConfig, AdcInput, AdcReference, Avr, ClockConfig, CompareConfig, EepromConfig,
    PinChangeInterrupt, PinState, PortConfig, Signal, TimerConfig, TwiAction, WatchdogConfig, ADC,
    CLOCK, EEPROM, PORT_B, PORT_C, PORT_D, SPI, TIMER_0, TIMER_1, TIMER_2, TINY_TIMER_1, TWI,
    USART_0, WATCHDOG,
};

const STEPS: u32 = 2000;
const RAM: u16 = 0x100;
const HZ: u32 = 16_000_000;

const ATMEGA328P: [u16; 73] = [
    0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x35, 0x36, 0x37, 0x3b, 0x3c, 0x3d, 0x3f,
    0x40, 0x41, 0x42, 0x44, 0x45, 0x46, 0x47, 0x48, 0x4c, 0x4d, 0x4e, 0x54, 0x5d, 0x5e, 0x5f, 0x60,
    0x61, 0x68, 0x69, 0x6b, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x78, 0x79, 0x7a, 0x7b, 0x7c, 0x80, 0x81,
    0x82, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0xb8, 0xb9,
    0xba, 0xbb, 0xbc, 0xc0, 0xc1, 0xc2, 0xc4, 0xc5, 0xc6,
];
const ATTINY85: [u16; 39] = [
    0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x2f, 0x30, 0x35, 0x36, 0x37, 0x38, 0x3c, 0x3d, 0x3e,
    0x3f, 0x41, 0x46, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f, 0x50, 0x51, 0x52, 0x53, 0x54,
    0x58, 0x59, 0x5a, 0x5b, 0x5d, 0x5e, 0x5f,
];
/// TCCR0B and TCCR1B: avr8js never returns when a timer counts edges that it makes itself.
const NO_CLOCK_PIN: [u16; 2] = [0x45, 0x81];

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 >> 8
    }
}

struct Hash(u32);

impl Hash {
    fn mix(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }
}

fn atmega328p() -> Avr {
    let mut avr = Avr::new(&[0; 0x1000], RAM);
    avr.add_clock(CLOCK, HZ);
    for port in [PORT_B, PORT_C, PORT_D] {
        avr.add_port(port);
    }
    for timer in [TIMER_0, TIMER_1, TIMER_2] {
        avr.add_timer(timer);
    }
    avr.add_usart(USART_0);
    avr.add_spi(SPI);
    avr.add_twi(TWI);
    avr.twis[0].attached = true;
    avr.add_adc(ADC);
    avr.add_eeprom(EEPROM, 1024);
    avr.add_watchdog(WATCHDOG);
    avr
}

const fn difference(positive: u8, negative: u8, gain: u8) -> AdcInput {
    AdcInput::Differential {
        positive,
        negative,
        gain,
    }
}
const GROUND: AdcInput = AdcInput::Constant { millivolts: 0 };
const TINY_INPUTS: [AdcInput; 16] = [
    AdcInput::SingleEnded(0),
    AdcInput::SingleEnded(1),
    AdcInput::SingleEnded(2),
    AdcInput::SingleEnded(3),
    difference(2, 2, 1),
    difference(2, 2, 20),
    difference(2, 3, 1),
    difference(2, 3, 20),
    difference(0, 0, 1),
    difference(0, 0, 20),
    difference(0, 1, 1),
    difference(0, 1, 20),
    AdcInput::Constant { millivolts: 1100 },
    GROUND,
    GROUND,
    AdcInput::Temperature,
];

const TINY_ADC: AdcConfig = AdcConfig {
    admux: 0x27,
    adcsra: 0x26,
    adcsrb: 0x23,
    adcl: 0x24,
    adch: 0x25,
    interrupt: 8,
    channels: 4,
    mux_mask: 0xf,
    inputs: &TINY_INPUTS,
    references: &[
        AdcReference::Avcc,
        AdcReference::Aref,
        AdcReference::Internal1V1,
        AdcReference::Reserved,
        AdcReference::Avcc,
        AdcReference::Aref,
        AdcReference::Internal2V56,
        AdcReference::Internal2V56,
    ],
};

/// The parts of an `ATtiny85` that avr8js has.
fn attiny85() -> Avr {
    const PORT: u16 = 0x38;
    const fn compare(ocr: u16, interrupt: u8, bit: u8, pin: u8) -> CompareConfig {
        CompareConfig {
            ocr,
            interrupt,
            flag: bit,
            enable: bit,
            port: PORT,
            pin,
        }
    }
    let mut avr = Avr::new(&[0; 0x1000], RAM);
    avr.add_clock(ClockConfig { clkpr: 0x46 }, HZ);
    let port = avr.add_port(PortConfig {
        pin_change: Some(PinChangeInterrupt {
            pcie: 5,
            pcicr: 0x5b,
            pcifr: 0x5a,
            pcmsk: 0x35,
            interrupt: 2,
            mask: 0x3f,
            offset: 0,
        }),
        ..PortConfig::new(0x36)
    });
    avr.add_timer(TimerConfig {
        compare: [
            compare(0x49, 10, 16, 0),
            compare(0x48, 11, 8, 1),
            CompareConfig::default(),
        ],
        overflow_interrupt: 5,
        overflow_flag: 2,
        overflow_enable: 2,
        tifr: 0x58,
        timsk: 0x59,
        tcnt: 0x52,
        tccra: 0x4a,
        tccrb: 0x53,
        clock_port: 0,
        clock_pin: 0,
        ..TIMER_0
    });
    avr.add_tiny_timer(TINY_TIMER_1);
    avr.add_usi(port, 0, 2);
    avr.add_adc(TINY_ADC);
    avr.add_eeprom(
        EepromConfig {
            ready_interrupt: 6,
            eecr: 0x3c,
            eedr: 0x3d,
            eearl: 0x3e,
            eearh: 0x3f,
            ..EEPROM
        },
        512,
    );
    avr.add_watchdog(WatchdogConfig {
        wdtcsr: 0x41,
        ..WATCHDOG
    });
    avr
}

/// What a port has said in one step.
struct Changes {
    /// Before the first and after the last change.
    old: u8,
    last: u8,
    /// Pin and level, in the order of time.
    pins: Vec<(u8, u8)>,
}

/// What the chip has said in one step.
#[derive(Default)]
struct Said {
    ports: [Option<Changes>; 3],
    others: Vec<Vec<u8>>,
}

impl Said {
    fn port(&mut self, port: u8, value: u8, old: u8) {
        let slot = &mut self.ports[usize::from(port)];
        let said = slot.get_or_insert_with(|| Changes {
            old,
            last: old,
            pins: Vec::new(),
        });
        for pin in 0..8 {
            if (said.last ^ value) >> pin & 1 != 0 {
                said.pins.push((pin, value >> pin & 1));
            }
        }
        said.last = value;
    }

    /// Only the order of the changes of each pin counts.
    fn mix_into(mut self, hash: &mut Hash) {
        for (port, said) in self.ports.into_iter().enumerate() {
            if let Some(mut said) = said {
                hash.mix(&[1, port as u8, said.old, said.last]);
                said.pins.sort_by_key(|&(pin, _)| pin); // keeps the order of equal ones
                for (pin, level) in said.pins {
                    hash.mix(&[pin, level]);
                }
            }
        }
        self.others.sort();
        for signal in self.others {
            hash.mix(&signal);
        }
    }
}

/// Collects what the chip has said, and answers.
fn hear(avr: &mut Avr, said: &mut Said) {
    let mut outputs = Vec::new();
    avr.cpu.take_outputs(&mut outputs);
    let Avr {
        cpu, spis, twis, ..
    } = avr;
    for output in outputs {
        let mut mix = |signal: &[u8]| said.others.push(signal.to_vec());
        match output.signal {
            Signal::Port {
                port, value, old, ..
            } => said.port(port, value, old),
            Signal::SerialSent { value, .. } => mix(&[2, value]),
            Signal::SerialReceived { value, .. } => mix(&[3, value]),
            Signal::SerialConfig { .. } => mix(&[4]),
            Signal::SpiStarted { value, .. } => {
                mix(&[5, value]);
                spis[0].answer(cpu, value ^ 0x5a);
            }
            Signal::Twi { action, .. } => match action {
                TwiAction::Start { repeated } => {
                    mix(&[6, u8::from(repeated)]);
                    twis[0].complete_start(cpu);
                }
                TwiAction::Connect { address, write } => {
                    mix(&[7, address, u8::from(write)]);
                    twis[0].complete_connect(cpu, address & 1 != 0);
                }
                TwiAction::Write { value } => {
                    mix(&[8, value]);
                    twis[0].complete_write(cpu, value & 1 != 0);
                }
                TwiAction::Read { ack } => {
                    mix(&[9, u8::from(ack)]);
                    twis[0].complete_read(cpu, 0xa5);
                }
                TwiAction::Stop => {
                    mix(&[10]);
                    twis[0].complete_stop(cpu);
                }
            },
            Signal::AdcStarted(input) => {
                let kind = match input {
                    AdcInput::SingleEnded(_) => 0,
                    AdcInput::Differential { .. } => 1,
                    AdcInput::Constant { .. } => 2,
                    AdcInput::Temperature => 3,
                };
                mix(&[11, kind]);
            }
            Signal::WatchdogReset => mix(&[12]),
            // BadOpcode is new and not in the recorded hashes.
            Signal::BadOpcode { .. }
            | Signal::ClockPrescaler(_)
            | Signal::AdcTrigger(_)
            | Signal::Host(_) => {}
        }
    }
}

fn run(mut avr: Avr, registers: &[u16], seed: u32) -> String {
    let mut random = Random(seed);
    let mut hash = Hash(0x811c_9dc5);
    let ports = avr.ports.len() as u32;
    if let Some(adc) = &mut avr.adc {
        for (i, volts) in adc.channel_values.iter_mut().enumerate() {
            *volts = i as f64 * 0.7;
        }
        adc.aref = 3.3;
    }
    let mut register = registers[0];
    for _ in 0..STEPS {
        let mut said = Said::default();
        match random.next() & 31 {
            0..12 => {
                if random.next() & 3 != 0 {
                    register = registers[random.next() as usize % registers.len()];
                }
                let [a, b, c] = [(); 3].map(|()| random.next());
                let mut value = match a & 3 {
                    0 => 1 << (b & 7),
                    1 => 1 << (b & 7) | 1 << (c & 7),
                    2 => b as u8,
                    _ => (b & c) as u8,
                };
                if NO_CLOCK_PIN.contains(&register) && value & 7 > 5 {
                    value &= !4;
                }
                avr.write_data(register, value);
                hear(&mut avr, &mut said);
            }
            12..15 => {
                let address = registers[random.next() as usize % registers.len()];
                let value = avr.read_data(address);
                hear(&mut avr, &mut said);
                hash.mix(&[value]);
            }
            15..17 => {
                let [a, b, c] = [(); 3].map(|()| random.next());
                avr.set_pin((a % ports) as u8, b as u8 & 7, c & 1 != 0);
                hear(&mut avr, &mut said);
            }
            17 => {
                let byte = random.next() as u8;
                if !avr.usarts.is_empty() {
                    hash.mix(&[u8::from(avr.receive(0, byte))]);
                }
            }
            18 => avr.cpu.data[0x5f] |= 0x80,
            _ => {
                let [a, b] = [(); 2].map(|()| random.next());
                avr.cpu.cycles += u64::from(if a & 3 != 0 {
                    1 + (b & 3)
                } else {
                    b & 0xffff >> (a >> 4 & 15)
                });
                while avr.fire_events() {
                    hear(&mut avr, &mut said);
                }
                hear(&mut avr, &mut said);
                avr.serve_interrupt();
            }
        }
        said.mix_into(&mut hash);
        let end = usize::from(avr.cpu.ram_end());
        hash.mix(&avr.cpu.data[..=end]);
        hash.mix(&avr.cpu.pc.to_le_bytes());
        hash.mix(&(avr.cpu.cycles as u32).to_le_bytes());
        for port in 0..ports as u8 {
            for pin in 0..8 {
                hash.mix(&[match avr.pin_state(port, pin) {
                    Some(PinState::Low) => 0,
                    Some(PinState::High) => 1,
                    Some(PinState::Input) => 2,
                    Some(PinState::InputPullUp) | None => 3,
                }]);
            }
        }
        hash.mix(&[avr.clock.prescaler() as u8]);
    }
    if let Some(eeprom) = &avr.eeprom {
        hash.mix(&eeprom.memory);
    }
    format!("{:08x}", hash.0)
}

#[test]
fn random_register_accesses_do_what_they_do_in_avr8js() {
    let expected = match std::env::var("EON_PROVA_POKES") {
        Ok(file) => std::fs::read_to_string(file).unwrap(),
        Err(_) => include_str!("expected.txt").into(),
    };
    let mut wrong = Vec::new();
    let mut runs = 0;
    for line in expected.lines() {
        let [chip, seed, hash] = line.split(' ').collect::<Vec<_>>()[..] else {
            panic!("not a line of record.mjs: {line}");
        };
        let seed = seed.parse().unwrap();
        let found = match chip {
            "atmega328p" => run(atmega328p(), &ATMEGA328P, seed),
            "attiny85" => run(attiny85(), &ATTINY85, seed),
            _ => panic!("unknown chip {chip}"),
        };
        runs += 1;
        if found != hash {
            wrong.push(line);
        }
    }
    assert!(runs > 0);
    assert!(wrong.is_empty(), "{} of {runs}: {wrong:#?}", wrong.len());
}
