// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The Arduino Uno R3 (docs/architecture.md, section 4.5): its headers and supplies are one part of metal,
//! and what is on the board are parts behind it.
//!
//! | Part | What |
//! |---|---|
//! | `uno` | headers: `0` to `13`, `A0` to `A5`, `A4.2`, `A5.2`, `AREF`, `IOREF`, `RESET`, `3.3V`, `5V`, `VIN`, `GND.1` to `GND.3` |
//! | `uno`, other names | `D0` to `D13`, `GND` (`GND.1`), `SDA` (`A4.2`), `SCL` (`A5.2`) |
//! | `uno/mcu` | the `ATmega328P` |
//! | `uno/usb` | the serial bridge to the computer. Its bytes are the serial monitor |
//! | `uno/l` | the LED beside pin 13. View 0 is its level |
//! | `uno/reset` | the button and the resistor that holds RESET high |

use crate::parts::{CHIP_AMPS, LOW_AMPS, USB_AMPS};
use crate::uart::{Format, Heard, Receiver, Sender};
use crate::{Builder, LoadError};
use eon_prova_kernel::{
    Behaviour, Causes, Ctx, Delay, Drive, Level, Of, PartSpec, PinRole, PinSpec, Sense, ViewWriter,
};
use eon_prova_time::{SimTime, Span};
use std::collections::VecDeque;

fn metal(name: &str, role: PinRole) -> PinSpec {
    PinSpec {
        name: name.into(),
        role,
        sense: None,
    }
}

/// The pins of the board itself.
pub(crate) fn header() -> Vec<PinSpec> {
    let mut header: Vec<PinSpec> = PORTS.map(|(name, _)| metal(name, PinRole::Io)).to_vec();
    header.extend(["RESET", "AREF", "VIN", "A4.2", "A5.2"].map(|n| metal(n, PinRole::Io)));
    header.extend(["GND.1", "GND.2", "GND.3"].map(|n| metal(n, PinRole::Rail(0.0))));
    header.extend(["5V", "IOREF"].map(|n| metal(n, PinRole::Rail(5.0))));
    header.push(metal("3.3V", PinRole::Rail(3.3)));
    header
}

pub(crate) fn build(board: &mut Builder<'_>) -> Result<(), LoadError> {
    board.choice("power")?;
    let baud = board.number_or("baud")?;
    let header = header();
    let same = |header: &[PinSpec], names: &[&str]| -> Vec<u16> {
        let numbers = (0_u16..).zip(header);
        let mine = numbers.filter(|(_, pin)| names.contains(&pin.name.as_str()));
        mine.map(|(number, _)| number).collect()
    };
    let joins = vec![
        same(&header, &["GND.1", "GND.2", "GND.3"]),
        same(&header, &["5V", "IOREF"]),
        same(&header, &["A4", "A4.2"]),
        same(&header, &["A5", "A5.2"]),
    ];
    let rail = |pin: &PinSpec| matches!(pin.role, PinRole::Rail(_));
    let rails: Vec<String> = header
        .iter()
        .filter(|p| rail(p))
        .map(|p| p.name.clone())
        .collect();
    board.rails(rails);
    board.add(PartSpec::metal(board.id(), header, joins));

    // As sketches and printed boards call them (eon-prova-spec, docs/project.md and wokwi.md). The two I2C
    // headers beside `AREF` are those of A4 and A5.
    for number in 0..14 {
        board.alias(&format!("D{number}"), &number.to_string());
    }
    for (other, name) in [("GND", "GND.1"), ("SDA", "A4.2"), ("SCL", "A5.2")] {
        board.alias(other, name);
    }
    board.same("A4.2", "A4");
    board.same("A5.2", "A5");
    for sum in [&CHIP_AMPS, &USB_AMPS, &LOW_AMPS] {
        board.limit(sum)?;
    }
    board.add_atmega328p("mcu")?;
    for (outside, inside) in PORTS
        .into_iter()
        .chain([("RESET", "RESET"), ("AREF", "AREF")])
    {
        board.show(outside, "mcu", inside);
    }
    let mut add = |name: &str, mut pins: Vec<PinSpec>, behaviour: Box<dyn Behaviour>, controls| {
        pins.push(metal("VCC", PinRole::Supply));
        pins.push(metal("GND", PinRole::Ground));
        let part = PartSpec::behaviour(&board.inner(name), pins, behaviour);
        board.add(part.controls(controls));
    };
    let bridge = Bridge::new(baud.map(|baud| Span::from_ps((1e12 / baud) as u64)));
    let pins = vec![metal("TXD", PinRole::Io), reading("RXD")];
    add("usb", pins, Box::new(bridge), vec![0.0; 2]);
    add("l", vec![reading("IN")], Box::<Led>::default(), vec![]);
    let pins = vec![metal("RESET", PinRole::Io)];
    add("reset", pins, Box::new(Reset), vec![0.0]);
    for part in ["mcu", "usb", "l", "reset"] {
        board.power(part, "5V", "GND.1");
    }
    board.wire(("usb", "TXD"), ("", "0"));
    board.wire(("usb", "RXD"), ("", "1"));
    board.wire(("l", "IN"), ("", "13"));
    board.wire(("reset", "RESET"), ("", "RESET"));
    board.link_baud(("mcu", 0), ("usb", BIT));
    board.control("serial", "usb", TYPED);
    board.control("reset", "reset", 0);
    board.monitor("usb", 0);
    Ok(())
}

/// The pins of the headers that are pins of the chip.
const PORTS: [(&str, &str); 20] = [
    ("0", "PD0"),
    ("1", "PD1"),
    ("2", "PD2"),
    ("3", "PD3"),
    ("4", "PD4"),
    ("5", "PD5"),
    ("6", "PD6"),
    ("7", "PD7"),
    ("8", "PB0"),
    ("9", "PB1"),
    ("10", "PB2"),
    ("11", "PB3"),
    ("12", "PB4"),
    ("13", "PB5"),
    ("A0", "PC0"),
    ("A1", "PC1"),
    ("A2", "PC2"),
    ("A3", "PC3"),
    ("A4", "PC4"),
    ("A5", "PC5"),
];

fn reading(name: &str) -> PinSpec {
    let sense = Some(Sense {
        fall: 0.3,
        rise: 0.6,
        of: Of::Supply,
    });
    PinSpec {
        name: name.into(),
        role: PinRole::Io,
        sense,
    }
}

const NOW: Delay = Delay::new(Span::from_ns(1));

/// The second controller of the board, which joins the serial port to the computer. It is joined to pins 0
/// and 1 through resistors of 1 kilohm, so whatever drives pin 0 from outside is stronger.
#[derive(Clone)]
struct Bridge {
    /// The length of a bit, if the monitor is set to a rate and does not follow the program.
    fixed: Option<Span>,
    /// Typed and not sent yet. It can only grow by what a host gives.
    typed: VecDeque<u8>,
    sender: Option<(Sender, Span)>,
    receiver: Option<(Receiver, Span)>,
    /// When the start bit of the byte in `receiver` came.
    began: SimTime,
}

// Its pins, timers and controls.
const TXD: u8 = 0;
const RXD: u8 = 1;
const SEND: u8 = 0;
const LISTEN: u8 = 1;
const TYPED: u8 = 0;
const BIT: u8 = 1;

const BRIDGE: f64 = 1.0 / 1_025.0;
const PULL_UP: f64 = 1.0 / 36_000.0;

impl Bridge {
    fn new(fixed: Option<Span>) -> Bridge {
        Bridge {
            fixed,
            typed: VecDeque::new(),
            sender: None,
            receiver: None,
            began: SimTime::ZERO,
        }
    }

    /// The length of a bit, once it is known.
    fn bit(&self, ctx: &Ctx<'_>) -> Option<Span> {
        let told = Span::from_ps(ctx.control(BIT) as u64);
        self.fixed.or((told != Span::ZERO).then_some(told))
    }

    fn send(&mut self, ctx: &mut Ctx<'_>) {
        if self.sender.is_none() {
            let Some(bit) = self.bit(ctx) else {
                return;
            };
            let Some(byte) = self.typed.pop_front() else {
                return;
            };
            self.sender = Some((Sender::new(Format::EIGHT_N_ONE, byte.into()), bit));
        }
        if let Some((sender, bit)) = &mut self.sender {
            if let Some(level) = sender.next() {
                let drive = if level.is_high() {
                    Drive::high(BRIDGE)
                } else {
                    Drive::low(BRIDGE)
                };
                ctx.drive(TXD, drive, NOW);
                ctx.wake(SEND, Delay::new(*bit));
            } else {
                self.sender = None;
                self.send(ctx);
            }
        }
    }

    fn listen(&mut self, ctx: &mut Ctx<'_>) {
        let Some((receiver, bit)) = &mut self.receiver else {
            return;
        };
        match receiver.hear(ctx.level(RXD)) {
            Heard::More => ctx.wake(LISTEN, Delay::new(*bit)),
            Heard::Nothing => self.receiver = None,
            Heard::Frame(frame) => {
                // It hands on what it hears, whatever the stop bit is: at a wrong rate that is garbage.
                self.receiver = None;
                ctx.serial_since(self.began, 0, frame.value as u8);
            }
        }
    }
}

impl Behaviour for Bridge {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.started() {
            ctx.drive(TXD, Drive::high(BRIDGE), NOW);
            ctx.drive(RXD, Drive::high(PULL_UP), NOW);
        }
        if why.control(TYPED) {
            self.typed.extend(ctx.bytes(TYPED));
        }
        if why.timer(SEND) || self.sender.is_none() {
            self.send(ctx);
        }
        if why.timer(LISTEN) {
            self.listen(ctx);
        }
        if why.pin(RXD) && ctx.level(RXD) == Level::Low && self.receiver.is_none() {
            if let Some(bit) = self.bit(ctx) {
                self.began = ctx.now();
                self.receiver = Some((Receiver::new(Format::EIGHT_N_ONE), bit));
                ctx.wake(LISTEN, Delay::new(Span::from_ps(bit.ps() / 2)));
            }
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

/// The LED beside pin 13. An amplifier stands between the two, so it does nothing to the pin.
#[derive(Clone, Default)]
struct Led {
    level: Level,
}

impl Behaviour for Led {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.started() {
            // What leaks away is enough to keep the LED dark, and pin 13 is not reported as floating on every
            // board whose program does not use it.
            ctx.drive(0, Drive::low(1e-6), NOW);
        }
        self.level = ctx.level(0);
    }

    fn view(&self, out: &mut ViewWriter<'_>) {
        out.level(0, self.level);
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

/// The button joins RESET to ground while its control is not 0.
#[derive(Clone)]
struct Reset;

impl Behaviour for Reset {
    fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
        let drive = if ctx.control(0) == 0.0 {
            Drive::high(1.0 / 10_000.0)
        } else {
            Drive::low(1.0 / 0.05)
        };
        ctx.drive(0, drive, NOW);
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(Reset)
    }
}
