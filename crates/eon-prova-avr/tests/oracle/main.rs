// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Real programs, run beside the records of avr8js 0.21.1 in `oracle/records`: the same state after every
//! 64 instructions and the same events in the same cycles. The records are those of the variant `patched`,
//! avr8js with the corrections of `oracle/patches`, which this crate has as well.
//!
//! The Arduino programs have to be built first (`oracle/README.md`). Without `oracle/build` only the ones
//! in the repository are compared, and the output names the others. With it, or with
//! `EON_PROVA_ORACLE=<folder>`, a program that is missing or not the recorded one is a failure.
//! For the exact instruction of a difference record the program with `--variant patched
//! --every 1 --block 1`.

#![allow(clippy::panic, reason = "a test, and its helpers")]

mod record;
mod replay;
mod sha256;

use std::fs;
use std::path::{Path, PathBuf};

use eon_prova_firmware::{read, Format, Limits, Target};
use record::Record;
use replay::{hash, wrong_byte, Replay};
use sha256::sha256;

const VARIANT: &str = "patched";

struct Program {
    name: String,
    record: Record,
    flash: Vec<u16>,
}

/// The programs that are there, and the names of those that are not.
fn programs() -> (Vec<Program>, Vec<String>) {
    let named = std::env::var_os("EON_PROVA_ORACLE").map(PathBuf::from);
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle");
    let strict = named.is_some() || own.join("build").is_dir();
    let records = named.unwrap_or(own).join("records");
    let index = fs::read_to_string(records.join("index.json")).unwrap_or_default();
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for line in index.lines().filter(|line| line.contains('{')) {
        let field = |name: &str| {
            let start = line.find(&format!("\"{name}\":\""));
            let value = start.and_then(|start| line[start + name.len() + 4..].split('"').next());
            value.unwrap_or_else(|| panic!("no {name} in the index: {line}"))
        };
        if field("variant") != VARIANT {
            continue;
        }
        let name = field("name").to_owned();
        let Ok(hex) = fs::read(records.join(field("hex"))) else {
            assert!(!strict, "{name} is missing: node oracle/build.mjs");
            missing.push(name);
            continue;
        };
        let same = sha256(&hex) == field("hexSha256");
        assert!(same, "{name} is not the program that was recorded");
        let record = Record::read(&fs::read(records.join(field("file"))).unwrap_or_default());
        let words = if record.chip == 1 { 0x4000 } else { 0x2_0000 };
        found.push(Program {
            name,
            record,
            flash: flash(&hex, words),
        });
    }
    (found, missing)
}

/// The recorder leaves what the program does not use at 0.
fn flash(hex: &[u8], words: usize) -> Vec<u16> {
    let image = read(hex, Format::IntelHex, Target::Avr, Limits::default());
    let mut flash = vec![0; words * 2];
    for segment in image.map(|image| image.segments).unwrap_or_default() {
        let start = segment.address as usize;
        flash[start..start + segment.bytes.len()].copy_from_slice(&segment.bytes);
    }
    let words = flash.as_chunks().0.iter();
    words.map(|&bytes| u16::from_le_bytes(bytes)).collect()
}

/// What has to change in the state for `hash` to be right.
fn explain(replay: &Replay, expected: u32) -> String {
    let state = replay.state();
    let cpu = &replay.avr.cpu;
    let place = format!("pc {:#06x} (word), cycle {}", cpu.pc, cpu.cycles);
    let data = usize::from(cpu.ram_end()) + 1;
    if hash(state.iter().copied()) == expected {
        return format!("{place}: the state is right again");
    }
    match wrong_byte(&state, expected) {
        Some((i, value)) if i < data => {
            format!("{place}: data {i:#06x} is {:#04x}, recorded {value:#04x}", state[i])
        }
        Some((i, value)) => format!(
            "{place}: byte {} behind the data (counters, pc, cycles) is {:#04x}, recorded {value:#04x}",
            i - data,
            state[i]
        ),
        None => format!("{place}: more than one byte is different"),
    }
}

/// Instruction by instruction, with every state hash.
fn compare(record: &Record, flash: &[u16]) -> Result<u64, String> {
    let mut replay = Replay::new(record, flash);
    let mut instructions = 0;
    let mut hashes = Vec::new();
    let mut blocks = record.blocks.iter();
    while !replay.is_over() {
        let next = replay.avr.cpu.cycles + 1;
        instructions += 1;
        replay
            .run(next)
            .map_err(|e| format!("instruction {instructions}: {e}"))?;
        if instructions % u64::from(record.every) != 0 {
            continue;
        }
        hashes.push(hash(replay.state()));
        if hashes.len() < record.block as usize && !replay.is_over() {
            continue;
        }
        let first = instructions + 1 - hashes.len() as u64 * u64::from(record.every);
        let Some(block) = blocks.next() else {
            return Err(format!(
                "instruction {instructions}: the record ends before"
            ));
        };
        if hash(hashes.iter().flat_map(|h| h.to_le_bytes())) != block.hash {
            return Err(format!(
                "between instructions {first} and {instructions}; there {} (cycle {} in the record)",
                explain(&replay, block.last),
                block.cycles
            ));
        }
        hashes.clear();
    }
    check_end(replay, record)?;
    if instructions != record.last.instructions {
        return Err(format!("{instructions} instructions"));
    }
    Ok(instructions)
}

/// As a host does it: from one stimulus or answer to the next. This shows whether [`Avr::run`] looks up
/// whenever it has to.
///
/// [`Avr::run`]: eon_prova_avr::Avr::run
fn compare_in_one_go(record: &Record, flash: &[u16]) -> Result<(), String> {
    let mut replay = Replay::new(record, flash);
    while !replay.is_over() {
        replay.run(replay.next_stop())?;
    }
    check_end(replay, record)
}

fn check_end(mut replay: Replay, record: &Record) -> Result<(), String> {
    let last = &record.last;
    if let Some(event) = replay.next_event() {
        return Err(format!("missing at the end: {event:?}"));
    }
    if hash(replay.state()) != last.hash {
        return Err(format!("at the end, {}", explain(&replay, last.hash)));
    }
    let avr = &replay.avr;
    let state = replay.state();
    let counters: Vec<u16> = avr.timers.iter().map(|t| t.counter(&avr.cpu)).collect();
    assert_eq!(state[..last.data.len()], last.data);
    assert_eq!(counters, last.tcnt);
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (last.pc, last.cycles));
    let eeprom = avr.eeprom.as_ref().map_or(&[][..], |e| &e.memory);
    if eeprom != last.eeprom {
        return Err("the EEPROM is different at the end".into());
    }
    Ok(())
}

#[test]
fn programs_do_what_they_do_in_avr8js() {
    let (programs, missing) = programs();
    let mut problems = Vec::new();
    let mut total = 0;
    for Program {
        name,
        record,
        flash,
    } in &programs
    {
        match compare(record, flash) {
            Ok(instructions) => {
                println!(
                    "{name}: {instructions} instructions, {} events",
                    record.events.len()
                );
                total += instructions;
            }
            Err(e) => problems.push(format!("{name}: {e}")),
        }
        if let Err(e) = compare_in_one_go(record, flash) {
            problems.push(format!("{name}, in one go: {e}"));
        }
    }
    println!(
        "{} programs, {total} instructions; not replayed, because not built: {missing:?}",
        programs.len()
    );
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(!programs.is_empty(), "no program to compare");
}

#[test]
fn a_wrong_byte_is_named() {
    let right: Vec<u8> = (0..200).map(|i| i as u8).collect();
    let mut wrong = right.clone();
    wrong[77] = 0;
    assert_eq!(wrong_byte(&wrong, hash(right.clone())), Some((77, 77)));
    wrong[78] = 0;
    assert_eq!(wrong_byte(&wrong, hash(right)), None);
}
