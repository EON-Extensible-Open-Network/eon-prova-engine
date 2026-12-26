// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Two chips, each with its own clock, that exchange bytes as 8N1 frames. The sender drives every bit on
//! its pin and the receiver looks at its own mid-bit times, so nothing helps them but the nets
//! (docs/architecture.md, sections 4.4, 7 and 11).

use crate::toys::{self, drive, pin, reading, Logic, Random, Walker, OUTPUT};
use eon_prova_kernel::{
    Behaviour, Causes, Core, CoreOutput, Ctx, Kernel, Level, Netlist, Options, PartSpec, PinIx,
    PinRole, PinSpec, RunStatus, Stop, TraceMode, Work,
};
use eon_prova_time::{Clock, Freq, SimTime, Span};

const BIT: u64 = 139; // 115 200 baud at 16 MHz

/// Sends a text and puts what it receives on eight pins, with a strobe that changes for every byte.
#[derive(Clone)]
struct Talker {
    pins: Vec<PinSpec>,
    clock: Clock,
    text: Vec<u8>,
    /// The bits sent so far, the stop bits included, and the cycle of the next one.
    sent: usize,
    next_bit: u64,
    rx: Level,
    /// The next bit to look at, the cycle of that, and the bits so far.
    frame: Option<(u32, u64, u16)>,
    /// The cycle at which the strobe follows the byte.
    strobe_at: Option<u64>,
    strobe: bool,
}

const RX: u16 = 0;
const TX: u16 = 1;
const STROBE: u16 = 2;
const DATA: u16 = 3;

impl Talker {
    fn new(text: &str, freq: Freq) -> Talker {
        let output = |name: &str| pin(name, PinRole::Io, None);
        let mut pins = vec![reading("rx"), output("tx"), output("strobe")];
        pins.extend((0..8).map(|i| output(&format!("d{i}"))));
        pins.extend(toys::supplies());
        Talker {
            pins,
            clock: Clock::new(SimTime::ZERO, freq),
            text: text.into(),
            sent: 0,
            next_bit: 0,
            rx: Level::Low,
            frame: None,
            strobe_at: None,
            strobe: false,
        }
    }

    fn next_cycle(&self) -> u64 {
        let frame = self.frame.map_or(u64::MAX, |f| f.1);
        self.next_bit
            .min(frame)
            .min(self.strobe_at.unwrap_or(u64::MAX))
    }

    fn act(&mut self, cycle: u64, out: &mut Vec<CoreOutput>) {
        let at = self.clock.at(cycle);
        let mut set = |pin, high| {
            let (pin, drive) = (PinIx(pin), drive(high, OUTPUT));
            out.push(CoreOutput::Drive { at, pin, drive });
        };
        if self.next_bit == cycle {
            // Idle for one frame first, then frames without a gap.
            let high = match self.sent.checked_sub(10).map(|bit| (bit / 10, bit % 10)) {
                None | Some((_, 9)) => true,
                Some((_, 0)) => false,
                Some((byte, bit)) => self.text[byte] >> (bit - 1) & 1 != 0,
            };
            set(TX, high);
            self.sent += 1;
            let more = self.sent < 10 + 10 * self.text.len();
            self.next_bit = if more { cycle + BIT } else { u64::MAX };
        }
        if self.strobe_at == Some(cycle) {
            self.strobe_at = None;
            self.strobe = !self.strobe;
            set(STROBE, self.strobe);
        }
        if let Some((bit, _, bits)) = self.frame.filter(|f| f.1 == cycle) {
            let bits = bits | u16::from(self.rx.is_high()) << bit;
            self.frame = (bit < 9).then_some((bit + 1, cycle + BIT, bits));
            // Without a stop bit it was no frame. That is how a clock that is 6 % fast shows: it looks at
            // every data bit in time, the last one only just, and at the stop bit too early.
            if bit == 9 && bits >> 9 & 1 != 0 {
                (0..8).for_each(|i| set(DATA + i, bits >> (i + 1) & 1 != 0));
                self.strobe_at = Some(cycle + 2);
            }
        }
    }
}

impl Core for Talker {
    fn pins(&self) -> &[PinSpec] {
        &self.pins
    }

    fn next_at(&self) -> SimTime {
        self.clock.at(self.next_cycle())
    }

    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop {
        while self.next_at() <= limit {
            if work.is_empty() {
                return Stop::Budget;
            }
            work.take(1);
            self.act(self.next_cycle(), out);
            if !out.is_empty() {
                return Stop::Output;
            }
        }
        Stop::Limit
    }

    fn input(&mut self, at: SimTime, pins: &[(PinIx, Level)]) {
        assert!(at < self.next_at());
        for &(pin, level) in pins {
            assert_eq!(pin, PinIx(RX));
            self.rx = level;
            if level == Level::Low && self.frame.is_none() {
                let start = self.clock.edge_at_or_after(at.after(Span::from_ps(1)));
                self.frame = Some((0, start + BIT / 2, 0));
            }
        }
    }

    fn boxed_clone(&self) -> Option<Box<dyn Core>> {
        Some(Box::new(self.clone()))
    }
}

/// Reads eight pins whenever the ninth changes.
#[derive(Clone)]
struct Reader;

impl Behaviour for Reader {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.pin(8) {
            let byte = (0..8).map(|i| u8::from(ctx.level(i).is_high()) << i).sum();
            ctx.serial(0, byte);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

const TO_B: &str = "Hello, board B! \u{7f}~U";
const TO_A: &str = "And hello, board A. @?";

/// `ppm`: how fast the clock of the second chip is. Beside them runs a third chip that knows nothing.
fn two_boards(ppm: i32, through_gates: bool) -> Netlist {
    let mut netlist = Netlist::default();
    netlist.parts.push(toys::power());
    let mut add = |part, id: &str| {
        netlist.parts.push(part);
        netlist.wires.extend(toys::powered(id));
    };
    let hz = Freq::hz(16_000_000).unwrap();
    for (id, text, freq) in [("a", TO_B, hz), ("b", TO_A, hz.off_by_ppm(ppm).unwrap())] {
        add(PartSpec::core(id, Box::new(Talker::new(text, freq))), id);
        let mut pins: Vec<PinSpec> = (0..8).map(|i| reading(&format!("d{i}"))).collect();
        pins.push(reading("strobe"));
        pins.extend(toys::supplies());
        let reader = format!("reader/{id}");
        add(
            PartSpec::behaviour(&reader, pins, Box::new(Reader)),
            &reader,
        );
    }
    add(
        PartSpec::core("lonely", Box::new(Walker::new(5, hz))),
        "lonely",
    );
    for gate in ["gate/ab", "gate/ba"] {
        add(toys::gate(gate, Logic::Buffer, 1, Span::from_ns(8)), gate);
    }
    for id in ["a", "b"] {
        let names = (0..8).map(|i| format!("d{i}")).chain(["strobe".into()]);
        let wires = names.map(|n| toys::wire(&format!("{id}:{n}"), &format!("reader/{id}:{n}")));
        netlist.wires.extend(wires);
    }
    netlist.wires.extend(if through_gates {
        vec![
            toys::wire("a:tx", "gate/ab:in0"),
            toys::wire("gate/ab:out", "b:rx"),
            toys::wire("b:tx", "gate/ba:in0"),
            toys::wire("gate/ba:out", "a:rx"),
        ]
    } else {
        vec![toys::wire("a:tx", "b:rx"), toys::wire("b:tx", "a:rx")]
    });
    netlist
}

/// What `a` and `b` have received, and the hash of the trace.
fn talk(ppm: i32, through_gates: bool, one_group: bool) -> ([Vec<u8>; 2], u64) {
    let options = Options {
        trace: TraceMode::Hash,
        one_group,
        ..Options::default()
    };
    let mut kernel = Kernel::new(two_boards(ppm, through_gates), &options).unwrap();
    // Alone: the third chip, and the gates when nothing is connected to them.
    let groups = if through_gates { 2 } else { 4 };
    assert_eq!(kernel.groups(), if one_group { 1 } else { groups });
    // In random pieces, because that must not matter.
    let mut random = Random(u64::from(one_group));
    let end = SimTime::ZERO.after(Span::from_ms(3));
    while kernel.run_until(end, Work::new(1 + random.next() % 1_000)) != RunStatus::Reached {}
    let received = ["reader/a", "reader/b"].map(|id| {
        let mut bytes = Vec::new();
        kernel.serial(kernel.part(id).unwrap(), 0, 0, &mut bytes);
        bytes
    });
    (received, kernel.trace_hash())
}

#[test]
fn bytes_go_both_ways_directly_and_through_gates() {
    for through_gates in [false, true] {
        for ppm in [0, 48, -20_000, 20_000] {
            let (received, hash) = talk(ppm, through_gates, false);
            assert_eq!(received, [TO_A.as_bytes(), TO_B.as_bytes()], "{ppm} ppm");
            let as_one = talk(ppm, through_gates, true);
            assert_eq!(as_one, (received, hash), "{ppm} ppm");
        }
    }
}

#[test]
fn clocks_that_differ_by_six_percent_do_not_understand_each_other() {
    for through_gates in [false, true] {
        for ppm in [-60_000, 60_000] {
            let ([a, b], _) = talk(ppm, through_gates, false);
            assert_ne!(a, TO_A.as_bytes(), "{ppm} ppm");
            assert_ne!(b, TO_B.as_bytes(), "{ppm} ppm");
        }
    }
}
