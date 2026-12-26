// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! No firmware and no host can panic or hang the port, or grow its memory without a limit.
//!
//! A case is one `u64` seed. `EON_PROVA_FUZZ=<count>` runs that many cases, from
//! `EON_PROVA_FUZZ_SEED=<first>` (default 1), on up to 12 threads. `EON_PROVA_FUZZ_ONE=<seed>` runs one.
//! `EON_PROVA_ORACLE=<folder>` also runs the hostile programs built in its `build` folder. For overflow
//! checks in a release build set `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true` and
//! `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true`.
//!
//! Every case runs three times: cut into random slices and single instructions, the same again, and in
//! the largest slices; all three have to do the same.

#![allow(clippy::panic, reason = "a test, and its helpers")]
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the test, not the engine: it runs on threads and guards against hangs by the clock"
)]

mod chips;
mod host;
mod program;
mod rng;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eon_prova_avr::{Avr, Output};
use eon_prova_firmware::{read, Format, Limits, Target};

use chips::Chip;
use host::Host;
use rng::Random;

/// The longest instruction: two cycles of a store or SBI, four more while the EEPROM is read
/// (`eeprom.rs`). CALL and RET with 22 bits of PC take five.
const MAX_INSTRUCTION: u64 = 6;
/// `Cpu::interrupt` adds two cycles.
const INTERRUPT: u64 = 2;
/// `run` starts an instruction only below its limit, so it ends at most this far beyond it.
const OVERSHOOT: u64 = MAX_INSTRUCTION - 1 + INTERRUPT;

/// `MAX_EVENTS_OF_A_KIND` in `cpu.rs`, times the kinds of [`eon_prova_avr::Event`].
const MAX_QUEUED: usize = 64 * 11;
/// Outputs of one register write, one event or one clock edge: at most three compare pins that are
/// taken over, three that are forced, a port and a setting.
const OUTPUTS_OF_A_STEP: usize = 8;
/// `MAX_CLOCK_EDGES` in `gpio.rs`: what one drain of the clock edges counts.
const CLOCK_EDGES: usize = 64;
/// The outputs of one `run`: it stops after the first instruction that has any, or after the rest of a
/// tick that a question had cut. At most that is one register write, then every queued event if all are
/// due in one tick, and the clock edges drained after the write and before and after each event.
const MAX_OUTPUTS: usize =
    OUTPUTS_OF_A_STEP * (1 + MAX_QUEUED + CLOCK_EDGES * (1 + 2 * MAX_QUEUED));

/// Cycles of a random case.
const BUDGET: u64 = 12_000;
const SHORT_CASES: u64 = 1000;
const HOSTILE: [&str; 9] = [
    "bad_opcodes",
    "interrupt_storm",
    "jump_below_zero",
    "jump_nowhere",
    "self_clock",
    "stack_over_registers",
    "stack_underflow",
    "watchdog_storm",
    "wild_store",
];
const HANG: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
enum Slicing {
    Random,
    Largest,
}

/// Where a case is, for the report and the guard against hangs.
#[derive(Default)]
struct Progress {
    seed: AtomicU64,
    step: AtomicU64,
    /// Counts every slice of every case of a thread.
    alive: AtomicU64,
}

#[derive(Default)]
struct Peaks {
    events: usize,
    outputs: usize,
}

/// What a run has done: a hash at every time the host acts, and the end.
struct Trace {
    marks: Vec<u64>,
    data: Vec<u8>,
    pc: u32,
    cycles: u64,
}

fn mix(hash: &mut u64, value: u64) {
    *hash = (*hash ^ value)
        .wrapping_mul(0x0100_0000_01b3)
        .rotate_left(23);
}

fn mix_state(hash: &mut u64, avr: &Avr) {
    let ram = &avr.cpu.data[..=usize::from(avr.cpu.ram_end())];
    for chunk in ram.chunks(8) {
        let mut bytes = [0; 8];
        bytes[..chunk.len()].copy_from_slice(chunk);
        mix(hash, u64::from_le_bytes(bytes));
    }
    mix(hash, u64::from(avr.cpu.pc));
    mix(hash, avr.cpu.cycles);
    mix(hash, avr.cpu.events() as u64);
    mix(hash, u64::from(avr.clock.prescaler()));
}

fn mix_output(hash: &mut u64, output: Output) {
    mix(hash, output.at);
    for byte in format!("{:?}", output.signal).bytes() {
        mix(hash, u64::from(byte));
    }
}

struct Run<'a> {
    avr: Avr,
    host: Host,
    hash: u64,
    progress: &'a Progress,
    peaks: &'a mut Peaks,
}

impl Run<'_> {
    fn check(&mut self) {
        let events = self.avr.cpu.events();
        assert!(events <= MAX_QUEUED, "{events} events are queued");
        self.peaks.events = self.peaks.events.max(events);
    }

    fn hear(&mut self) {
        let hash = &mut self.hash;
        self.host
            .hear(&mut self.avr, |output| mix_output(hash, output));
    }

    fn count_outputs(&mut self) {
        let outputs = self.avr.cpu.outputs().len();
        assert!(outputs <= MAX_OUTPUTS, "{outputs} outputs of one run");
        self.peaks.outputs = self.peaks.outputs.max(outputs);
    }

    /// `Avr::run`, with what it promises.
    fn run(&mut self, limit: u64) {
        let start = self.avr.cpu.cycles;
        self.avr.run(limit);
        let cycles = self.avr.cpu.cycles;
        let waiting = !self.avr.cpu.outputs().is_empty();
        assert!(
            cycles >= limit || waiting,
            "run({limit}) returned at {cycles} without output"
        );
        // The rest of a tick that a question has cut is done even if the limit is already reached.
        let most = (limit + OVERSHOOT).max(start + INTERRUPT);
        assert!(
            cycles <= most,
            "run({limit}) from {start} ended at {cycles}"
        );
        self.count_outputs();
        if waiting {
            // A host that does not take them: nothing more happens.
            let before = (cycles, self.avr.cpu.pc, self.avr.cpu.outputs().len());
            self.avr.run(limit + 100);
            let after = (
                self.avr.cpu.cycles,
                self.avr.cpu.pc,
                self.avr.cpu.outputs().len(),
            );
            assert_eq!(before, after, "run goes on over waiting outputs");
        }
    }

    fn slice(&mut self) {
        self.check();
        self.progress.step.fetch_add(1, Relaxed);
        self.progress.alive.fetch_add(1, Relaxed);
    }

    /// Single instructions, as `run` does them. A question at or beyond `until` ends them in the middle of
    /// a tick, as it ends `run`: the host acts first, and the next `run` does the rest.
    fn single(&mut self, count: u64, until: u64) {
        // Does the rest of a tick that a question has cut, and no instruction. It can ask again.
        loop {
            self.run(self.avr.cpu.cycles);
            if self.avr.cpu.outputs().is_empty() {
                break;
            }
            self.hear();
        }
        for _ in 0..count {
            if self.avr.cpu.cycles >= until {
                return;
            }
            let before = self.avr.cpu.cycles;
            self.avr.instruction();
            while self.avr.fire_events() {
                self.count_outputs();
                self.hear();
                if self.avr.cpu.cycles >= until {
                    return;
                }
            }
            self.avr.serve_interrupt();
            assert!(self.avr.cpu.cycles > before, "no progress");
            self.count_outputs();
            self.hear();
            self.slice();
        }
    }

    fn until(&mut self, budget: u64, slicing: Slicing, random: &mut Random) -> Vec<u64> {
        let mut marks = Vec::new();
        let mut next = self.avr.cpu.cycles + 1;
        let end = next + budget;
        // Cycles that the host skips are not of the budget.
        while self.avr.cpu.cycles < end + self.host.jumped {
            while self.avr.cpu.cycles < next {
                if slicing == Slicing::Largest {
                    self.run(next);
                } else if random.one_in(4) {
                    self.single(1 + random.below(64), next);
                } else {
                    let most = random.pick(&[1, 8, 200, 5000]);
                    self.run(next.min(self.avr.cpu.cycles + 1 + random.below(most)));
                }
                self.hear();
                self.slice();
            }
            let mut hash = self.hash;
            mix_state(&mut hash, &self.avr);
            marks.push(hash);
            let wait = self.host.act(&mut self.avr);
            self.check();
            self.hear();
            next = self.avr.cpu.cycles + wait;
        }
        marks
    }
}

/// A case: how to make its chip, what the host is made of, and how long it runs.
struct Case<'a> {
    seed: u64,
    budget: u64,
    build: &'a dyn Fn() -> (Avr, &'static [u16]),
}

impl Case<'_> {
    fn trace(&self, slicing: Slicing, progress: &Progress, peaks: &mut Peaks) -> Trace {
        let (mut avr, registers) = (self.build)();
        let host = Host::new(self.seed ^ 0x0f0f_0f0f_0f0f_0f0f, registers, &mut avr);
        let mut run = Run {
            avr,
            host,
            hash: 0,
            progress,
            peaks,
        };
        progress.step.store(0, Relaxed);
        let mut slices = Random(self.seed ^ 0x3333_3333_3333_3333);
        let marks = run.until(self.budget, slicing, &mut slices);
        let cpu = &run.avr.cpu;
        let behind = usize::from(cpu.ram_end()) + 1;
        assert!(
            cpu.data[behind..].iter().all(|&byte| byte == 0),
            "a byte behind the RAM is not 0"
        );
        Trace {
            marks,
            data: cpu.data.to_vec(),
            pc: cpu.pc,
            cycles: cpu.cycles,
        }
    }

    fn check(&self, progress: &Progress, peaks: &mut Peaks) {
        let first = self.trace(Slicing::Random, progress, peaks);
        for (name, slicing) in [("again", Slicing::Random), ("sliced", Slicing::Largest)] {
            let other = self.trace(slicing, progress, peaks);
            let differs = first
                .marks
                .iter()
                .zip(&other.marks)
                .position(|(a, b)| a != b);
            assert!(differs.is_none(), "{name}: differs at mark {differs:?}");
            assert_eq!(first.marks.len(), other.marks.len(), "{name}: marks");
            assert_eq!(
                (first.pc, first.cycles),
                (other.pc, other.cycles),
                "{name}: PC and cycles"
            );
            assert!(first.data == other.data, "{name}: data");
        }
    }
}

const KINDS: [&str; 4] = ["words", "instructions", "peripherals", "sizes"];

fn kind(seed: u64) -> &'static str {
    KINDS[(seed % 4) as usize]
}

/// A length of flash in words: mostly small.
fn length(random: &mut Random) -> usize {
    let most = random.pick(&[3, 32, 32, 256, 256, 1024, 0x4000]);
    random.below(most + 1) as usize
}

fn random_case(seed: u64, progress: &Progress, peaks: &mut Peaks) {
    let build = move || {
        let mut random = Random(seed);
        let chip = if random.one_in(3) {
            Chip::Attiny85
        } else {
            Chip::Atmega328p
        };
        let registers = chip.registers();
        let mut length = length(&mut random);
        let avr = match seed % 4 {
            0 => chip.whole(&program::words(&mut random, length)),
            1 => chip.whole(&program::valid(&mut random, registers, length)),
            2 => chip.whole(&program::set_up(&mut random, registers, length)),
            _ => {
                if random.one_in(64) {
                    // More than 128 KB, so return addresses take three bytes.
                    length = random.pick(&[0x10000, 0x10001, 0x20000]);
                }
                let flash = match random.below(3) {
                    0 => program::words(&mut random, length),
                    1 => program::valid(&mut random, registers, length),
                    _ => program::set_up(&mut random, registers, length),
                };
                let ram = random.pick(&[0, 1, 2, 32, 256, 512, 2048, 0x2000, 0xff00, 0xffff]);
                chip.partial(&flash, ram, &mut random)
            }
        };
        (avr, registers)
    };
    Case {
        seed,
        budget: BUDGET,
        build: &build,
    }
    .check(progress, peaks);
}

fn message(panic: &(dyn std::any::Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("panic")
}

/// Aborts the process if one of the threads has not moved for [`HANG`].
fn guard(progress: &[Progress], done: &AtomicU64, threads: u64) {
    let mut last: Vec<(u64, Instant)> = vec![(u64::MAX, Instant::now()); progress.len()];
    while done.load(Relaxed) < threads {
        std::thread::sleep(Duration::from_millis(20));
        for (worker, (last, since)) in progress.iter().zip(&mut last) {
            let alive = worker.alive.load(Relaxed);
            if alive != *last {
                (*last, *since) = (alive, Instant::now());
            } else if since.elapsed() > HANG && alive != u64::MAX {
                let seed = worker.seed.load(Relaxed);
                let step = worker.step.load(Relaxed);
                eprintln!("HANG: seed {seed} ({}), step {step}", kind(seed));
                std::process::abort();
            }
        }
    }
}

/// Runs `case` for each number below `count` on several threads; returns the failures.
fn run_all(count: u64, case: impl Fn(u64, &Progress, &mut Peaks) + Sync) -> (Vec<String>, Peaks) {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = threads.min(12);
    let progress: Vec<Progress> = (0..threads).map(|_| Progress::default()).collect();
    let next = AtomicU64::new(0);
    let done = AtomicU64::new(0);
    let failures = Mutex::new(Vec::new());
    let most = Mutex::new(Peaks::default());
    std::thread::scope(|scope| {
        for worker in &progress {
            let (next, done, failures, most, case) = (&next, &done, &failures, &most, &case);
            scope.spawn(move || {
                let mut peaks = Peaks::default();
                loop {
                    let number = next.fetch_add(1, Relaxed);
                    let full = failures.lock().is_ok_and(|f: _| Vec::len(&f) >= 10);
                    if number >= count || full {
                        break;
                    }
                    let run = AssertUnwindSafe(|| case(number, worker, &mut peaks));
                    if let Err(panic) = catch_unwind(run) {
                        let seed = worker.seed.load(Relaxed);
                        let step = worker.step.load(Relaxed);
                        let text = format!(
                            "seed {seed} ({}), case {number}, step {step}: {}",
                            kind(seed),
                            message(&*panic)
                        );
                        eprintln!("FAILED {text}");
                        if let Ok(mut failures) = failures.lock() {
                            failures.push(text);
                        }
                    }
                }
                if let Ok(mut most) = most.lock() {
                    most.events = most.events.max(peaks.events);
                    most.outputs = most.outputs.max(peaks.outputs);
                }
                worker.alive.store(u64::MAX, Relaxed);
                done.fetch_add(1, Relaxed);
            });
        }
        guard(&progress, &done, threads as u64);
    });
    (
        failures.into_inner().unwrap_or_default(),
        most.into_inner().unwrap_or_default(),
    )
}

fn number(name: &str) -> Option<u64> {
    let text = std::env::var(name).ok()?;
    let number = text.parse();
    Some(number.unwrap_or_else(|_| panic!("{name} is not a number: {text}")))
}

#[test]
fn random_firmware_and_hosts_cannot_break_the_chip() {
    let one = number("EON_PROVA_FUZZ_ONE");
    let long = number("EON_PROVA_FUZZ");
    let first = one.or_else(|| number("EON_PROVA_FUZZ_SEED")).unwrap_or(1);
    let count = if one.is_some() {
        1
    } else {
        long.unwrap_or(SHORT_CASES)
    };
    let started = Instant::now();
    let (failures, most) = run_all(count, |i, progress, peaks| {
        let seed = first.wrapping_add(i);
        progress.seed.store(seed, Relaxed);
        random_case(seed, progress, peaks);
    });
    eprintln!(
        "fuzz: {count} cases from seed {first} in {:.1?}, {} failures; most events {}, most outputs {}",
        started.elapsed(),
        failures.len(),
        most.events,
        most.outputs
    );
    assert!(
        failures.is_empty(),
        "rerun with EON_PROVA_FUZZ_ONE=<seed>:\n{}",
        failures.join("\n")
    );
}

/// The program's words, or nothing if it has not been built.
fn hostile(name: &str) -> Option<Vec<u16>> {
    let folder = std::path::PathBuf::from(std::env::var_os("EON_PROVA_ORACLE")?);
    let hex = std::fs::read(folder.join("build").join(format!("{name}.hex"))).ok()?;
    let image = read(&hex, Format::IntelHex, Target::Avr, Limits::default());
    let image = image.unwrap_or_else(|error| panic!("{name}: {error:?}"));
    let mut bytes = vec![0xff; 0x8000];
    for segment in image.segments {
        let start = segment.address as usize;
        bytes[start..start + segment.bytes.len()].copy_from_slice(&segment.bytes);
    }
    let words = bytes.as_chunks().0.iter();
    Some(words.map(|&pair| u16::from_le_bytes(pair)).collect())
}

#[test]
fn hostile_programs_cannot_break_the_chip() {
    let mut programs = Vec::new();
    let mut missing = Vec::new();
    for name in HOSTILE {
        match hostile(name) {
            Some(flash) => programs.push((name, flash)),
            None => missing.push(name),
        }
    }
    if !missing.is_empty() {
        eprintln!("hostile programs that are absent: {}", missing.join(" "));
    }
    let long = number("EON_PROVA_FUZZ").is_some();
    let (hosts, budget) = if long { (64, 2_000_000) } else { (1, 40_000) };
    let count = programs.len() as u64 * hosts;
    let (failures, most) = run_all(count, |i, progress, peaks| {
        let (name, flash) = &programs[(i % programs.len() as u64) as usize];
        let seed = i / programs.len() as u64;
        progress.seed.store(seed, Relaxed);
        let build = || {
            let chip = Chip::Atmega328p;
            (chip.whole(flash), chip.registers())
        };
        let case = Case {
            seed,
            budget,
            build: &build,
        };
        let run = catch_unwind(AssertUnwindSafe(|| case.check(progress, peaks)));
        if let Err(panic) = run {
            panic!("{name}, host {seed}: {}", message(&*panic));
        }
    });
    eprintln!(
        "hostile: {} programs, {count} cases, {} failures; most events {}, most outputs {}",
        programs.len(),
        failures.len(),
        most.events,
        most.outputs
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
