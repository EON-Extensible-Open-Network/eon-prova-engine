// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Parts and a chip for the tests, and random numbers.

use eon_prova_kernel::{
    Behaviour, Causes, Core, CoreOutput, Ctx, Delay, Drive, Level, Of, PartSpec, PinIx, PinRef,
    PinRole, PinSpec, Sense, Stop, ViewWriter, Work,
};
use eon_prova_time::{Clock, Freq, SimTime, Span};

/// `SplitMix64`.
#[derive(Clone)]
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

pub const OUTPUT: f64 = 1.0 / 25.0;
pub const PULL_UP: f64 = 1.0 / 35_000.0;
/// No mix of the two above gives exactly one of these voltages.
pub const LOGIC: Sense = Sense {
    fall: 0.31,
    rise: 0.59,
    of: Of::Supply,
};

pub fn drive(high: bool, siemens: f64) -> Drive {
    if high {
        Drive::high(siemens)
    } else {
        Drive::low(siemens)
    }
}

pub fn pin(name: &str, role: PinRole, sense: Option<Sense>) -> PinSpec {
    let name = name.into();
    PinSpec { name, role, sense }
}

pub fn reading(name: &str) -> PinSpec {
    pin(name, PinRole::Io, Some(LOGIC))
}

pub fn supplies() -> [PinSpec; 2] {
    let supply = |name, role| pin(name, role, None);
    [
        supply("GND", PinRole::Ground),
        supply("VCC", PinRole::Supply),
    ]
}

/// Metal with a ground and 5 V, as the header of a board.
pub fn power() -> PartSpec {
    let rail = |name, volts| pin(name, PinRole::Rail(volts), None);
    PartSpec::metal("power", vec![rail("GND", 0.0), rail("5V", 5.0)], vec![])
}

pub fn wire(a: &str, b: &str) -> (PinRef, PinRef) {
    let pin = |name: &str| {
        let (part, pin) = name.split_once(':').unwrap();
        PinRef::new(part, pin)
    };
    (pin(a), pin(b))
}

/// The two wires that give a part its power.
pub fn powered(part: &str) -> [(PinRef, PinRef); 2] {
    [
        wire("power:GND", &format!("{part}:GND")),
        wire("power:5V", &format!("{part}:VCC")),
    ]
}

#[derive(Clone, Copy, Debug)]
pub enum Logic {
    Buffer,
    Nand,
    Xor,
}

impl Logic {
    pub fn of(self, mut inputs: impl Iterator<Item = bool>) -> bool {
        match self {
            Logic::Buffer => inputs.next().unwrap_or(false),
            Logic::Nand => !inputs.all(|high| high),
            Logic::Xor => inputs.filter(|&high| high).count() % 2 == 1,
        }
    }
}

/// A gate that answers after its delay. Pins: inputs, output, ground, supply.
#[derive(Clone)]
pub struct Gate {
    logic: Logic,
    inputs: u8,
    delay: Delay,
    planned: Option<bool>,
}

pub fn gate(id: &str, logic: Logic, inputs: u8, delay: Span) -> PartSpec {
    let mut pins: Vec<PinSpec> = (0..inputs).map(|i| reading(&format!("in{i}"))).collect();
    pins.push(pin("out", PinRole::Io, None));
    pins.extend(supplies());
    let gate = Gate {
        logic,
        inputs,
        delay: Delay::new(delay),
        planned: None,
    };
    PartSpec::behaviour(id, pins, Box::new(gate))
}

impl Behaviour for Gate {
    fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
        let out = self
            .logic
            .of((0..self.inputs).map(|pin| ctx.level(pin).is_high()));
        if self.planned != Some(out) {
            self.planned = Some(out);
            ctx.drive(self.inputs, drive(out, OUTPUT), self.delay);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

/// Counts the rising edges of a pin, shows the number, and gives a byte out for each. Its control sets a
/// second pin, and bytes that arrive there are given out too.
#[derive(Clone, Default)]
pub struct Counter {
    edges: u64,
}

pub fn counter(id: &str) -> PartSpec {
    let mut pins = vec![reading("in"), reading("out")];
    pins.extend(supplies());
    PartSpec::behaviour(id, pins, Box::new(Counter::default())).controls(vec![0.0])
}

impl Behaviour for Counter {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.pin(0) && ctx.level(0).is_high() {
            self.edges += 1;
            ctx.serial(0, self.edges as u8);
        }
        if why.control(0) {
            for i in 0..ctx.bytes(0).len() {
                ctx.serial(1, ctx.bytes(0)[i]);
            }
            ctx.drive(1, drive(ctx.control(0) > 0.5, OUTPUT), Delay::MIN);
        }
    }

    fn view(&self, out: &mut ViewWriter<'_>) {
        out.number(0, self.edges as f64);
        out.level(1, Level::from(self.edges % 2 == 1));
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

/// A chip whose program is a stream of random numbers into which every level it sees is mixed. So one
/// input that comes too early or too late changes all it does from there on.
#[derive(Clone)]
pub struct Walker {
    pins: Vec<PinSpec>,
    clock: Clock,
    cycle: u64,
    asleep: bool,
    levels: u64,
    random: Random,
    /// Inputs at the start of the next action or after it. There must never be one.
    late: u32,
}

pub const WALKER_PINS: u16 = 4;

impl Walker {
    pub fn new(seed: u64, freq: Freq) -> Walker {
        let mut pins: Vec<PinSpec> = (0..WALKER_PINS)
            .map(|i| reading(&format!("p{i}")))
            .collect();
        pins.extend(supplies());
        Walker {
            pins,
            clock: Clock::new(SimTime::ZERO, freq),
            cycle: 0,
            asleep: false,
            levels: 0,
            random: Random(seed),
            late: 0,
        }
    }
}

impl Core for Walker {
    fn pins(&self) -> &[PinSpec] {
        &self.pins
    }

    fn next_at(&self) -> SimTime {
        self.clock.at(self.cycle)
    }

    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop {
        while self.next_at() <= limit {
            if work.is_empty() {
                return Stop::Budget;
            }
            work.take(1);
            self.random.0 ^= self.levels;
            let start = self.cycle;
            self.cycle += 1 + self.random.next() % 4;
            self.asleep = self.random.one_in(64);
            if self.asleep {
                // until a timer wakes it, if no input does before
                self.cycle += 1_000;
            }
            if self.random.one_in(8) {
                for _ in 0..=self.random.below(3) {
                    let high = self.random.one_in(2);
                    let siemens = [OUTPUT, OUTPUT, PULL_UP, 0.0][self.random.below(4)];
                    out.push(CoreOutput::Drive {
                        at: self.clock.at(start + self.random.next() % 6),
                        pin: PinIx(self.random.next() as u16 % WALKER_PINS),
                        drive: drive(high, siemens),
                    });
                }
                return Stop::Output;
            }
        }
        Stop::Limit
    }

    fn input(&mut self, at: SimTime, pins: &[(PinIx, Level)]) {
        self.late += u32::from(at >= self.next_at());
        for &(pin, level) in pins {
            self.levels = self.levels & !(1 << pin.0) | u64::from(level.is_high()) << pin.0;
        }
        if self.asleep {
            self.asleep = false;
            self.cycle = self.clock.edge_at_or_after(at.after(Span::from_ps(1)));
        }
        assert_eq!(self.late, 0, "an input at {at} comes too late");
    }

    fn boxed_clone(&self) -> Option<Box<dyn Core>> {
        Some(Box::new(self.clone()))
    }
}
