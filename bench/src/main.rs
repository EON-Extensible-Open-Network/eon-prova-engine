// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! How many times faster than the chip is the simulation? See README.md.
//!
//! A whole ATmega328P at 16 MHz. The host does what it has to: it runs a millisecond at a time and takes
//! the outputs whenever the chip stops for them.

mod power;

use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use eon_prova_avr::Avr;
use power::Mode;

const HZ: u32 = 16_000_000;
const RUNS: usize = 7;
const SECONDS: u64 = 5;

struct Program {
    name: &'static str,
    source: &'static str,
    /// Times real time, at least: with full speed asked for, and in efficiency mode.
    budget: (f64, f64),
}

const PROGRAMS: [Program; 2] = [
    Program {
        name: "arduino",
        source: include_str!("../programs/arduino.asm"),
        budget: (15.0, 3.0),
    },
    Program {
        name: "pwm",
        source: include_str!("../programs/pwm.asm"),
        budget: (12.0, 3.0),
    },
];

struct Run {
    speed: f64,
    outputs: usize,
    state: u64,
}

/// Simulates `SECONDS` of the chip, noting for every millisecond on which kind of core it ran.
fn run(flash: &[u16], fast: &[bool], cores: &mut (u32, u32)) -> Run {
    let mut avr = Avr::atmega328p(flash, HZ);
    let mut outputs = Vec::new();
    let mut heard = 0;
    let end = SECONDS * u64::from(HZ);
    let mut stop = 0;
    let start = Instant::now();
    while stop < end {
        stop += u64::from(HZ) / 1000;
        while avr.cpu.cycles < stop {
            avr.run(stop);
            avr.cpu.take_outputs(&mut outputs);
            heard += outputs.len();
        }
        match fast.get(power::processor()) {
            Some(true) => cores.0 += 1,
            Some(false) => cores.1 += 1,
            None => {}
        }
    }
    let speed = SECONDS as f64 / start.elapsed().as_secs_f64();
    let state = avr.cpu.data.iter().fold(avr.cpu.cycles, |hash, &byte| {
        hash.wrapping_mul(31).wrapping_add(u64::from(byte))
    });
    Run {
        speed,
        outputs: heard,
        state,
    }
}

const MODES: [(Mode, &str); 3] = [
    (Mode::Default, "default"),
    (Mode::Full, "full speed"),
    (Mode::Efficiency, "efficiency"),
];

/// One program in one mode, in a process that has done nothing else: after a change of mode inside a
/// running process Windows may leave it for seconds on the kind of core it was on.
/// Prints its line, which ends with the state, and says whether the budget is met.
fn measure(program: &Program, mode: Mode, label: &str) -> Result<bool, String> {
    let fast = power::performance_cores();
    let flash = eon_prova_avrasm::assemble(program.source)
        .map_err(|errors| format!("{}: {errors:?}", program.name))?
        .words;
    power::ask(mode)?;
    let mut cores = (0, 0);
    let runs: Vec<Run> = (0..RUNS).map(|_| run(&flash, &fast, &mut cores)).collect();
    let state = runs[0].state;
    if runs.iter().any(|r| r.state != state) {
        return Err(format!("{}: the state differs between runs", program.name));
    }
    let all: Vec<String> = runs.iter().map(|r| format!("{:.1}", r.speed)).collect();
    let mut speeds: Vec<f64> = runs.iter().map(|r| r.speed).collect();
    speeds.sort_by(f64::total_cmp);
    let median = speeds[RUNS / 2];
    let samples = cores.0 + cores.1;
    let share = if samples == 0 {
        "cores unknown".to_owned()
    } else {
        let p = 100.0 * f64::from(cores.0) / f64::from(samples);
        format!("P {p:.0}% E {:.0}%", 100.0 - p)
    };
    println!(
        "{:7} {label:10} median {median:5.1}x  [{}]  {share}  outputs/s {}  state {state:x}",
        program.name,
        all.join(" "),
        runs[0].outputs as u64 / SECONDS,
    );
    let least = match mode {
        Mode::Full => program.budget.0,
        Mode::Efficiency if cfg!(windows) => program.budget.1,
        _ => 0.0,
    };
    Ok(median >= least)
}

/// Every program in every mode, each in a process of its own. Says whether every budget is met.
fn measure_all(check: bool) -> Result<bool, String> {
    if !cfg!(windows) {
        println!("not Windows: nothing is asked of the system, so all three modes are the default one, the efficiency budget is not compared and the kind of core is unknown");
    }
    let myself = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut met = true;
    for program in &PROGRAMS {
        let mut first_state = None;
        for (_, label) in MODES {
            let child = Command::new(&myself)
                .args([program.name, label])
                .stderr(Stdio::inherit())
                .output()
                .map_err(|e| e.to_string())?;
            let line = String::from_utf8_lossy(&child.stdout);
            print!("{line}");
            let state = match (child.status.code(), line.trim_end().rsplit_once("state ")) {
                (Some(0 | MISSED), Some((_, state))) => state.to_owned(),
                _ => return Err(format!("{} {label}: the measurement failed", program.name)),
            };
            if *first_state.get_or_insert_with(|| state.clone()) != state {
                return Err(format!("{}: the state differs between modes", program.name));
            }
            if check && child.status.code() == Some(MISSED) {
                println!("under budget: {} {label}", program.name);
                met = false;
            }
        }
    }
    Ok(met)
}

/// Exit status of a measurement under its budget.
const MISSED: i32 = 3;

fn main() -> ExitCode {
    if cfg!(debug_assertions) {
        eprintln!("a debug build says nothing about speed: cargo run --release");
        return ExitCode::from(2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => measure_all(false).map(|_| 0),
        ["--check"] => measure_all(true).map(|met| u8::from(!met)),
        // How `measure_all` starts its processes.
        [name, label] => match (
            PROGRAMS.iter().find(|p| p.name == name),
            MODES.iter().find(|m| m.1 == label),
        ) {
            (Some(program), Some(&(mode, _))) => {
                measure(program, mode, label).map(|met| if met { 0 } else { MISSED as u8 })
            }
            _ => Err("no such program or mode".to_owned()),
        },
        _ => {
            eprintln!("usage: cargo run --release [-- --check]");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(status) => ExitCode::from(status),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
