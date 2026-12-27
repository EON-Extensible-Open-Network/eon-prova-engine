// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Whole boards beside the records of avr8js 0.21.1 in `oracle/records`: the same edges on every pin and the
//! same serial bytes, at the same times. Here everything goes over the nets. The bytes are heard bit by bit
//! by the serial bridge of the board, and those that come in are sent bit by bit to the pin of the chip.
//!
//! **What the time of a byte is.** The record has the cycle at which the frame begins, which is
//! [`SerialByte::began`], the falling edge of the start bit: the write to UDR, or for a byte that waited in
//! UDR the end of the frame before it. The board knows the byte 9.5 bits later, in the middle of the stop bit.
//!
//! The Arduino programs have to be built first (`oracle/README.md`). Without `oracle/build` only the one in
//! the repository is compared. With `EON_PROVA_ORACLE=<folder>`, or with that folder, a program that is
//! missing or not the recorded one is a failure.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test, and its helpers")]

#[allow(dead_code, reason = "shared with the tests of the chip")]
#[path = "../../crates/eon-prova-avr/tests/oracle/record.rs"]
mod record;
#[path = "../../crates/eon-prova-avr/tests/oracle/sha256.rs"]
mod sha256;

use eon_prova_engine::firmware::{read, Format, Image, Limits, Target};
use eon_prova_engine::kernel::{
    Behaviour, Causes, Ctx, Delay, Drive, PartSpec as KernelPart, PinRole, PinSpec, Source,
};
use eon_prova_engine::{
    Circuit, ControlValue, Diagnostic, Edge, InputEvent, Level, Options, PartLibrary, PartSpec,
    PinRef, Raised, RunStatus, SimTime, Simulation, Span, Work,
};
use record::{Event, Record};
use sha256::sha256;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const VARIANT: &str = "patched";

const NOT_IN_A_RECORD: [&str; 4] = [
    Diagnostic::ADC_NOT_SIMULATED,
    Diagnostic::SPI_NOT_SIMULATED,
    Diagnostic::TWI_NOT_SIMULATED,
    Diagnostic::BAD_OPCODE,
];

/// Why a program is not compared.
const LEFT_OUT: [(&str, &str); 11] = [
    ("cov_mega", "another chip"),
    ("cov_adc", "voltages come in, slice 2"),
    ("sensor_logger", "voltages come in, slice 2"),
    ("servo_knob", "voltages come in, slice 2"),
    ("watchdog_sleeper", "voltages come in, slice 2"),
    ("cov_twi", "devices answer on the two-wire bus, slice 3"),
    (
        "i2c_registers",
        "devices answer on the two-wire bus, slice 3",
    ),
    ("cov_spi", "a device answers on SPI, slice 3"),
    ("spi_display", "a device answers on SPI, slice 3"),
    (
        "cov_wdt_clkpr",
        "a record has cycles, and here they change their length",
    ),
    (
        "cov_usart",
        "frames of other formats than the 8N1 of the serial monitor",
    ),
];

/// Its voltages are given to its pins.
const FED_VOLTAGES: [&str; 1] = ["analog_print"];

/// It writes at random to the registers of the serial port, also while a byte is on its way.
const ONLY_PINS: &str = "cov_registers";

const CYCLE: Span = Span::from_ps(62_500);

fn cycle(n: u64) -> SimTime {
    SimTime::from_ps(n * CYCLE.ps())
}

struct Program {
    name: String,
    record: Record,
    image: Image,
}

/// The programs that are there, and the names of those that are not.
fn programs() -> (Vec<Program>, Vec<String>) {
    let named = std::env::var_os("EON_PROVA_ORACLE").map(PathBuf::from);
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("oracle");
    let strict = named.is_some() || own.join("build").is_dir();
    let records = named.unwrap_or(own).join("records");
    let index = fs::read_to_string(records.join("index.json")).unwrap_or_default();
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for line in index.lines().filter(|line| line.contains('{')) {
        let field = |name: &str| {
            let start = line.find(&format!("\"{name}\":\""));
            let value = start.and_then(|start| line[start + name.len() + 4..].split('"').next());
            value.unwrap_or_else(|| panic!("no {name} in the index: {line}"))
        };
        let name = field("name").to_owned();
        if field("variant") != VARIANT || LEFT_OUT.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let Ok(hex) = fs::read(records.join(field("hex"))) else {
            assert!(!strict, "{name} is missing: node oracle/build.mjs");
            missing.push(name);
            continue;
        };
        let same = sha256(&hex) == field("hexSha256");
        assert!(same, "{name} is not the program that was recorded");
        found.push(Program {
            name,
            record: Record::read(&fs::read(records.join(field("file"))).unwrap_or_default()),
            image: read(&hex, Format::IntelHex, Target::Avr, Limits::default()).unwrap(),
        });
    }
    (found, missing)
}

/// A pin of the board by the port and the bit of a record; `None` for the two of the crystal.
fn pin(port: u8, bit: u8) -> Option<String> {
    match (port, bit) {
        (0, 0..=5) => Some((8 + bit).to_string()),
        (1, 0..=5) => Some(format!("A{bit}")),
        (2, 0..=7) => Some(bit.to_string()),
        _ => None,
    }
}

/// Every pin of the board that has a pin of a port behind it.
fn pins() -> impl Iterator<Item = (u8, u8, String)> {
    let all = (0..3).flat_map(|port| (0..8).map(move |bit| (port, bit)));
    all.filter_map(|(port, bit)| Some((port, bit, pin(port, bit)?)))
}

/// Gives pins the levels and voltages of a list at the times of the list.
#[derive(Clone)]
struct Hands {
    /// The last one first.
    left: Vec<(SimTime, u8, Drive)>,
}

impl Behaviour for Hands {
    fn react(&mut self, _why: &Causes, ctx: &mut Ctx<'_>) {
        let soon = ctx.now().after(Delay::MIN.span());
        while let Some(&(at, pin, drive)) = self.left.last() {
            if at > soon {
                ctx.wake(0, Delay::new(Span::from_ps(at.since(soon).ps())));
                return;
            }
            self.left.pop();
            ctx.drive(pin, drive, Delay::MIN);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(self.clone())
    }
}

/// The part library gives a type its attributes as text and numbers, so the list comes as text.
fn hands(part: &mut eon_prova_engine::Builder<'_>) -> Result<(), eon_prova_engine::LoadError> {
    let mut left = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let list = part.text("list", "")?;
    for item in list.split_whitespace() {
        let mut fields = item.split(',');
        let mut next = || fields.next().unwrap_or_default();
        let (at, name, to) = (next().parse::<u64>().unwrap(), next(), next());
        let drive = match to {
            "0" => Drive::low(1.0),
            "1" => Drive::high(1.0),
            volts => Drive {
                source: Source::Volts(volts.strip_prefix('v').unwrap().parse().unwrap()),
                siemens: 1.0,
            },
        };
        let number = names.iter().position(|n| n == name).unwrap_or_else(|| {
            names.push(name.into());
            names.len() - 1
        });
        left.push((SimTime::from_ps(at), number as u8, drive));
    }
    left.reverse();
    let spec = |name: &str, role| PinSpec {
        name: name.into(),
        role,
        sense: None,
    };
    let mut pins: Vec<PinSpec> = names.iter().map(|n| spec(n, PinRole::Io)).collect();
    pins.push(spec("VCC", PinRole::Supply));
    pins.push(spec("GND", PinRole::Ground));
    part.add(KernelPart::behaviour(
        part.id(),
        pins,
        Box::new(Hands { left }),
    ));
    Ok(())
}

/// A stimulus of cycle n acts before the first instruction that starts in n or later. On a net that is a
/// change just before n.
fn just_before(n: u64) -> SimTime {
    SimTime::from_ps((n * CYCLE.ps()).saturating_sub(1))
}

/// The board with everything that the record does to its pins.
fn circuit(program: &Program) -> Circuit {
    let mut list = Vec::new();
    let mut touched = BTreeSet::new();
    for s in program.record.stimuli.iter().filter(|s| s.kind == 1) {
        let name = pin(s.a, s.b).unwrap();
        let item = format!("{},{name},{}", just_before(s.cycle).ps(), s.c);
        list.push((s.cycle, item));
        touched.insert(name);
    }
    // The voltages of the analog channels, of the programs that are compared with them.
    let volts = program.record.stimuli.iter().filter(|s| s.kind == 3);
    for s in volts.filter(|_| FED_VOLTAGES.contains(&program.name.as_str())) {
        let name = format!("A{}", s.a);
        list.push((
            s.cycle,
            format!("{},{name},v{}", just_before(s.cycle).ps(), s.value),
        ));
        touched.insert(name);
    }
    // Stable, so what acts in one cycle stays in the order of the record.
    list.sort_by_key(|item| item.0);
    let list: Vec<String> = list.into_iter().map(|item| item.1).collect();
    let wire = |a: (&str, &str), b: (&str, &str)| (PinRef::new(a.0, a.1), PinRef::new(b.0, b.1));
    let mut connections = vec![
        wire(("hands", "VCC"), ("uno", "5V")),
        wire(("hands", "GND"), ("uno", "GND.2")),
    ];
    connections.extend(touched.iter().map(|n| wire(("hands", n), ("uno", n))));
    Circuit {
        parts: vec![
            PartSpec::new("uno", "arduino-uno-r3"),
            PartSpec::new("hands", "hands").with("list", list.join(" ").as_str()),
        ],
        connections,
        programs: vec![("uno".into(), program.image.clone())],
        ..Circuit::default()
    }
}

/// The levels that a pin has on its net: what the chip drives, or its pull-up. An input without one keeps
/// its last level, but for pin 13, which the LED beside it makes low. Of several changes in one cycle the net shows the last.
fn expected(events: &[Event], (port, bit): (u8, u8)) -> Vec<(u64, Level)> {
    let mut changes: Vec<(u64, Level)> = Vec::new();
    for e in events.iter().filter(|e| (e.kind, e.a) == (1, port)) {
        let [value, ddr] = [e.b, e.c].map(|register| register >> bit & 1 != 0);
        if value || ddr || (port, bit) == (0, 5) {
            changes.retain(|c| c.0 != e.cycle);
            changes.push((e.cycle, Level::from(value)));
        }
    }
    let mut last = Level::Low;
    changes.retain(|&(_, level)| std::mem::replace(&mut last, level) != level);
    changes
}

/// Answers how many edges and bytes were equal.
fn compare(program: &Program) -> (usize, usize) {
    let (name, record) = (&program.name, &program.record);
    let mut library = PartLibrary::standard();
    library.add("hands", hands);
    let circuit = circuit(program);
    let (mut simulation, notices) =
        Simulation::new(&circuit, &library, &Options::default()).unwrap();
    assert_eq!(notices, []);
    let mut probes = Vec::new();
    for (port, bit, pin) in pins() {
        let from_outside = |s: &record::Stimulus| {
            (s.kind, s.a, s.b) == (1, port, bit) || (s.kind, port, s.a) == (3, 1, bit)
        };
        // The two of the serial port are heard by the bridge. A pin that the record moves shows nothing.
        let serial = port == 2 && bit < 2;
        if !serial && !record.stimuli.iter().any(from_outside) {
            let probe = simulation.probe(&PinRef::new("uno", &pin), 1_000_000);
            probes.push(((port, bit), pin, probe.unwrap()));
        }
    }
    let typed = simulation.control("uno", "serial").unwrap();
    for e in record.events.iter().filter(|e| (e.kind, e.c) == (3, 1)) {
        // The bridge begins to send 1 ns after it gets the byte.
        let event = InputEvent {
            at: SimTime::from_ps(cycle(e.cycle).ps() - 1_000),
            part: typed.part,
            control: typed.number,
            value: ControlValue::Bytes(vec![e.b]),
        };
        simulation.input_at(event).unwrap();
    }
    let end = cycle(record.run_cycles);
    // The last byte is still on its way at the end of the record.
    let later = end.after(Span::from_ms(2));
    let status = simulation.run_until(later, Work::new(u64::MAX));
    assert_eq!(status, RunStatus::Reached, "{name}");

    let mut equal = 0;
    for (place, pin, probe) in probes {
        let mut edges: Vec<Edge> = Vec::new();
        simulation.edges(probe, 0, &mut edges);
        let found: Vec<(u64, Level)> = edges
            .iter()
            .filter(|e| e.at < end)
            .map(|e| (e.at.ps(), e.level))
            .collect();
        let recorded = expected(&record.events, place).into_iter();
        let recorded: Vec<_> = recorded.map(|(n, level)| (cycle(n).ps(), level)).collect();
        same(&format!("{name}, pin {pin}"), &found, &recorded);
        equal += found.len();
    }
    let mut bytes = Vec::new();
    let monitor = simulation.monitor("uno").unwrap();
    simulation.serial(monitor, 0, &mut bytes);
    let sent: Vec<_> = record.events.iter().filter(|e| e.kind == 2).collect();
    let recorded = record.frames.iter().zip(&sent);
    let recorded: Vec<(u64, u8)> = recorded.map(|(&n, e)| (cycle(n).ps(), e.b)).collect();
    let found = bytes.iter().filter(|b| b.began < end);
    let found: Vec<(u64, u8)> = found.map(|b| (b.began.ps(), b.byte)).collect();
    let compared = if name == ONLY_PINS { 0 } else { found.len() };
    if name != ONLY_PINS {
        same(&format!("{name}, serial"), &found, &recorded);
    }
    // What the engine says about its own limits is not in a record.
    let said = simulation.diagnostics().iter();
    // Two of the programs move pins from outside that they also drive themselves. The hands hold them with 1 ohm
    // against the 25 of the chip, which is far over its 40 mA; a record has no currents. Between two pins of
    // the board there is no such excuse.
    let hands = simulation.part("hands");
    let by_hand = |d: &Raised| d.what.code == Diagnostic::OUTPUT_CONFLICT && hands == Some(d.part);
    let said: Vec<_> = said
        .filter(|d| !NOT_IN_A_RECORD.contains(&d.what.code) && !by_hand(d))
        .collect();
    assert!(said.is_empty(), "{name}: {said:?}");
    assert!(equal + compared > 0, "{name}: nothing to compare");
    (equal, compared)
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, found: &[T], recorded: &[T]) {
    if let Some(i) = (0..found.len().max(recorded.len())).find(|&i| found.get(i) != recorded.get(i))
    {
        panic!(
            "{what}, number {i} of {} (recorded {}): {:?}, recorded {:?}",
            found.len(),
            recorded.len(),
            found.get(i),
            recorded.get(i)
        );
    }
}

#[test]
fn boards_do_what_avr8js_has_done() {
    let (programs, missing) = programs();
    assert!(!programs.is_empty(), "no records");
    let mut wrong = Vec::new();
    for program in &programs {
        let name = &program.name;
        match std::panic::catch_unwind(|| compare(program)) {
            Ok((edges, bytes)) => println!("{name}: {edges} edges, {bytes} bytes equal"),
            Err(_) => wrong.push(name),
        }
    }
    for (name, why) in LEFT_OUT {
        println!("{name}: left out: {why}");
    }
    println!("not built: {missing:?}");
    assert!(wrong.is_empty(), "different: {wrong:?}");
}
