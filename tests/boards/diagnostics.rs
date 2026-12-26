// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a person is told: a unit that is not simulated yet, and a word that is no instruction.

use crate::golden::{load, unos, us};
use crate::programs::blink;
use crate::run;
use crate::uno::{press, uno};
use eon_prova_engine::{Circuit, Diagnostic, Options, PartSpec, PinRef, Severity, Simulation};

const CYCLE: u64 = 62_500;

/// Ten cycles: the watchdog resets after 16 ms, and pin 13 changes once after each start.
const AGAIN_AND_AGAIN: &str = "ldi r17, 0x18
    sts 0x60, r17 ; WDTCSR: allow a change,
    ldi r17, 0x08
    sts 0x60, r17 ; then reset after 16 ms
    sbi 0x04, 5
    sbi 0x03, 5
";

/// The only thing that is said, as code, cycle of its time, pins and values.
fn said(simulation: &Simulation) -> (&'static str, u64, Vec<u16>, Vec<f64>) {
    let all = simulation.diagnostics();
    assert_eq!(all.len(), 1, "{all:?}");
    let it = &all[0];
    assert_eq!((it.what.severity, it.count), (Severity::Warning, 1));
    assert_eq!(simulation.id_of(it.part), "uno/mcu");
    assert_eq!(it.at.ps() % CYCLE, 0);
    let what = it.what.clone();
    (what.code, it.at.ps() / CYCLE, what.pins, what.values)
}

fn told_once(source: &str) -> (&'static str, u64, Vec<u16>, Vec<f64>) {
    again(uno(&format!("{AGAIN_AND_AGAIN}{source}")))
}

/// Runs past two resets by the watchdog and one by the button, and takes a copy on the way.
fn again(mut simulation: Simulation) -> (&'static str, u64, Vec<u16>, Vec<f64>) {
    let led = simulation.probe(&PinRef::new("uno", "13"), 100).unwrap();
    run(&mut simulation, us(10));
    let mut copy = simulation.try_clone().unwrap();
    for it in [&mut simulation, &mut copy] {
        run(it, us(40_000));
        press(it, 1.0);
        run(it, us(41_000));
        press(it, 0.0);
        run(it, us(50_000));
    }
    let mut edges = Vec::new();
    simulation.edges(led, 0, &mut edges);
    assert!(edges.len() >= 4, "it did not start again: {edges:?}");
    assert_eq!(said(&copy), said(&simulation));
    assert_eq!(copy.trace_hash(), simulation.trace_hash());
    said(&simulation)
}

#[test]
fn the_analog_converter_is_told_once_with_its_pin() {
    let source = "ldi r16, 0x43 ; AVCC, channel 3
        sts 0x7c, r16
        ldi r16, 0xc0 ; on, and start
loop:   sts 0x7a, r16
        rjmp loop";
    assert_eq!(
        told_once(source),
        (Diagnostic::ADC_NOT_SIMULATED, 14, vec![11], vec![])
    );
    // The temperature is no pin.
    let source = "ldi r16, 0xc8\n sts 0x7c, r16\n ldi r16, 0xc0\n sts 0x7a, r16\nloop: rjmp loop";
    assert_eq!(told_once(source).2, Vec::<u16>::new());
}

#[test]
fn spi_is_told_once_with_its_four_pins() {
    let source = "ldi r16, 0x50 ; on, master
        out 0x2c, r16
        ldi r16, 0x55
loop:   out 0x2e, r16
        rjmp loop";
    assert_eq!(
        told_once(source),
        (Diagnostic::SPI_NOT_SIMULATED, 13, vec![2, 3, 4, 5], vec![])
    );
}

#[test]
fn the_two_wire_bus_is_told_once_with_sda_and_scl() {
    let source = "ldi r16, 0xa4 ; TWINT, TWSTA, TWEN
loop:   sts 0xbc, r16
        rjmp loop";
    // The emulator says it when the instruction, which takes two cycles, is over.
    assert_eq!(
        told_once(source),
        (Diagnostic::TWI_NOT_SIMULATED, 13, vec![12, 13], vec![])
    );
}

#[test]
fn a_word_that_is_no_instruction_is_told_once_with_its_address() {
    // BREAK is one, and does nothing. The other word is at byte 18, after eight words and BREAK.
    let source = format!("{AGAIN_AND_AGAIN}nop\nloop: nop\n rjmp loop");
    let mut circuit = unos(&[("uno", &source)], &[]);
    circuit.programs[0].1.segments[0].bytes[16..20].copy_from_slice(&[0x98, 0x95, 0xff, 0xff]);
    assert_eq!(
        again(load(&circuit, &Options::default())),
        (Diagnostic::BAD_OPCODE, 11, vec![], vec![18.0, 65_535.0])
    );
}

#[test]
fn an_empty_flash_is_told_at_address_0_and_blink_is_not() {
    let empty = Circuit {
        parts: vec![PartSpec::new("uno", "arduino-uno-r3")],
        ..Circuit::default()
    };
    let mut simulation = load(&empty, &Options::default());
    run(&mut simulation, us(20_000));
    assert_eq!(
        said(&simulation),
        (Diagnostic::BAD_OPCODE, 0, vec![], vec![0.0, 65_535.0])
    );

    let mut simulation = load(&unos(&[("uno", &blink(90))], &[]), &Options::default());
    run(&mut simulation, us(20_000));
    assert_eq!(simulation.diagnostics(), []);
}
