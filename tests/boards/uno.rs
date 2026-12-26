// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! One board and the person in front of it, and the bare chip.

use crate::programs::{blink, echo, serial, EIGHT_N_ONE};
use crate::{assembled, edges_until, load, monitor, monitor_times, run, unos, us};
use eon_prova_engine::{
    Circuit, ControlValue, Diagnostic, FrameMark, Level, Options, PartSpec, PinRef, RunStatus,
    SimTime, Simulation, StreamId, Work,
};

const BIT: u64 = 9_000_000; // 144 cycles, in picoseconds
const CYCLE: u64 = 62_500;

fn uno(source: &str) -> Simulation {
    load(&unos(&[("uno", source)], &[]), &Options::default())
}

fn press(simulation: &mut Simulation, value: f64) -> SimTime {
    let button = simulation.control("uno", "reset").unwrap();
    simulation
        .input(button, ControlValue::Number(value))
        .unwrap()
}

fn type_in(simulation: &mut Simulation, text: &[u8]) -> SimTime {
    let serial = simulation.control("uno", "serial").unwrap();
    let bytes = ControlValue::Bytes(text.into());
    simulation.input(serial, bytes).unwrap()
}

#[test]
fn what_is_typed_reaches_the_program_and_its_answer_the_monitor() {
    let mut simulation = uno(&echo());
    // Before the program has set up its port nobody knows the rate: it is sent when that is done.
    assert!(type_in(&mut simulation, b"now") < us(1));
    run(&mut simulation, us(1_000));
    let typed = type_in(&mut simulation, b"later");
    run(&mut simulation, us(2_000));
    assert_eq!(monitor(&simulation, "uno"), b"nowlater");
    let times = monitor_times(&simulation, "uno");
    // The answer begins after the ten bits of the byte and the few instructions of the interrupt.
    let answer = times[3].began.since(typed).ps() - 10 * BIT;
    assert!((5 * CYCLE..20 * CYCLE).contains(&answer), "{answer} ps");
    for byte in &times {
        assert_eq!(byte.at.since(byte.began).ps(), 9 * BIT + BIT / 2);
    }
    assert_eq!(simulation.diagnostics(), []);
}

#[test]
fn a_monitor_that_is_set_to_a_rate_stays_there() {
    let hear = |baud: f64| {
        let source = format!(
            "{} ldi r18, 0x55\n sts 0xc6, r18\nloop: rjmp loop",
            serial(EIGHT_N_ONE)
        );
        let mut circuit = unos(&[("uno", &source)], &[]);
        circuit.parts[0] = circuit.parts[0].clone().with("baud", baud);
        let mut simulation = load(&circuit, &Options::default());
        run(&mut simulation, us(5_000));
        monitor(&simulation, "uno")
    };
    assert_eq!(hear(111_111.0), [0x55]);
    // Its first bit lasts for a whole byte of the program: a start bit, and then the quiet line.
    assert_eq!(hear(9_600.0), []);
    // At half the rate it looks between the bits of the program, at every second one.
    assert_ne!(hear(55_555.0), [0x55]);
}

/// The chip has one register to shift from and one to wait in. avr8js takes any number.
#[test]
fn a_program_that_does_not_wait_loses_what_does_not_fit() {
    let source = format!(
        "{} ldi r18, 1\n ldi r19, 2\n ldi r20, 3
        sts 0xc6, r18\n sts 0xc6, r19\n sts 0xc6, r20
loop:   rjmp loop",
        serial(EIGHT_N_ONE)
    );
    let mut simulation = uno(&source);
    run(&mut simulation, us(1_000));
    let bytes = monitor_times(&simulation, "uno");
    assert_eq!(bytes.iter().map(|b| b.byte).collect::<Vec<_>>(), [1, 2]);
    // The second follows the first without a gap.
    assert_eq!(bytes[1].began.since(bytes[0].began).ps(), 10 * BIT);
}

#[test]
fn a_transmitter_that_is_off_sends_nothing() {
    let off = "ldi r18, 65\n sts 0xc6, r18\nloop: rjmp loop";
    let mut simulation = uno(off);
    assert_eq!(edges_until(&mut simulation, "uno:1", us(1_000)).len(), 1); // the pull-up of the bridge
    assert_eq!(monitor(&simulation, "uno"), []);
}

/// Counts in the RAM how often it has begun, and says so.
fn count_starts() -> String {
    format!(
        "{}
        lds r18, 0x100
        inc r18
        sts 0x100, r18
        sts 0xc6, r18
        sbi 0x05, 5
loop:   rjmp loop",
        serial(EIGHT_N_ONE)
    )
}

#[test]
fn the_reset_button_starts_the_program_again_and_keeps_the_memory() {
    let mut simulation = uno(&count_starts());
    let led = simulation.probe(&PinRef::new("uno", "13"), 100).unwrap();
    run(&mut simulation, us(200));
    let pressed = press(&mut simulation, 1.0);
    run(&mut simulation, us(300));
    let released = press(&mut simulation, 0.0);
    run(&mut simulation, us(500));
    // Twice more, and the second time while a byte is on its way: it is cut off.
    for (value, until) in [(1.0, 510), (0.0, 530), (1.0, 700), (0.0, 1_000)] {
        press(&mut simulation, value);
        run(&mut simulation, us(until));
    }
    let bytes = monitor(&simulation, "uno");
    assert_eq!((bytes.len(), bytes[0], bytes[1], bytes[3]), (4, 1, 2, 4));
    assert_ne!(bytes[2], 3);

    let mut edges = Vec::new();
    simulation.edges(led, 0, &mut edges);
    let levels: Vec<Level> = edges.iter().map(|e| e.level).collect();
    assert_eq!(&levels[..3], [Level::High, Level::Low, Level::High]);
    // The pin lets go within a cycle, and the time from the start to the LED is the same as at first.
    let nanosecond = 1_000;
    assert!(edges[1].at.since(pressed).ps() <= CYCLE + 2 * nanosecond);
    let again = edges[2].at.since(released).ps() - edges[0].at.since(SimTime::ZERO).ps();
    assert!(again <= CYCLE + nanosecond, "{again} ps");
}

#[test]
fn a_chip_that_is_held_in_reset_does_nothing() {
    let mut simulation = load(
        &unos(&[("uno", &blink(1))], &["uno:RESET uno:GND.1"]),
        &Options::default(),
    );
    assert_eq!(edges_until(&mut simulation, "uno:13", us(1_000)), []);
}

fn chip(source: &str, wires: &[&str]) -> Circuit {
    let mut circuit = unos(&[("power", "loop: rjmp loop")], wires);
    let part = PartSpec::new("chip", "atmega328p").with("clock_hz", 8e6);
    circuit.parts.push(part);
    circuit.programs.push(("chip".into(), assembled(source)));
    circuit
}

#[test]
fn a_bare_chip_has_its_own_clock_and_needs_a_supply() {
    let powered = ["chip:VCC power:5V", "chip:GND power:GND.1"];
    let source = "sbi 0x04, 5\nloop: sbi 0x03, 5\nrjmp loop";
    let mut simulation = load(&chip(source, &powered), &Options::default());
    let edges = edges_until(&mut simulation, "chip:PB5", us(1));
    let times: Vec<u64> = edges.iter().map(|e| e.0).collect();
    assert_eq!(times, [250_000, 750_000]); // cycles 2 and 6 of 125 ns

    let mut simulation = load(&chip(source, &powered[..1]), &Options::default());
    assert_eq!(edges_until(&mut simulation, "chip:PB5", us(1_000)), []);
    let codes: Vec<&str> = simulation
        .diagnostics()
        .iter()
        .map(|d| d.what.code)
        .collect();
    assert_eq!(codes, [Diagnostic::NOT_POWERED]);
}

#[test]
fn a_program_can_slow_down_its_own_clock() {
    // Half the clock from the second STS on; then an edge every 4 cycles.
    let source = "sbi 0x04, 5
        ldi r16, 0x80
        ldi r17, 1
        sts 0x61, r16
        sts 0x61, r17
loop:   sbi 0x03, 5
        rjmp loop";
    let mut simulation = uno(source);
    let edges = edges_until(&mut simulation, "uno:13", us(2));
    let times: Vec<u64> = edges.iter().map(|e| e.0 / CYCLE).collect();
    // As in avr8js the second STS writes in its first cycle, number 6. So it lasts for two long cycles, and
    // the loop begins at 6 + 2 * 2.
    assert_eq!(times, [10, 18, 26]);
}

#[test]
fn a_slow_clock_makes_slow_bytes() {
    let source = format!(
        "ldi r16, 0x80\n ldi r17, 2\n sts 0x61, r16\n sts 0x61, r17
        {}
        ldi r18, 0x41\n sts 0xc6, r18
loop:   rjmp loop",
        serial(EIGHT_N_ONE)
    );
    let mut simulation = uno(&source);
    run(&mut simulation, us(1_000));
    let bytes = monitor_times(&simulation, "uno");
    assert_eq!(bytes.len(), 1);
    assert_eq!(bytes[0].byte, 0x41);
    assert_eq!(
        bytes[0].at.since(bytes[0].began).ps(),
        4 * (9 * BIT + BIT / 2)
    );
}

#[test]
fn a_window_sees_the_led_of_the_board() {
    let mut simulation = uno("sbi 0x04, 5\n sbi 0x05, 5\nloop: rjmp loop");
    run(&mut simulation, us(20_000));
    let mut frame = Vec::new();
    let mark = simulation.frame(FrameMark(0), &mut frame);
    let led = simulation.part("uno/l").unwrap();
    let mut expected = led.0.to_le_bytes().to_vec();
    expected.extend([0, 0, 1, 0, 0, 0, 1]); // view 0, a level, one byte: high
    assert_eq!((mark, frame), (FrameMark(1), expected));
}

#[test]
fn a_stream_of_a_probe_has_the_times_and_the_levels() {
    let mut simulation = uno("sbi 0x04, 5\nloop: sbi 0x03, 5\nrjmp loop");
    let probe = simulation.probe(&PinRef::new("uno", "13"), 10).unwrap();
    run(&mut simulation, SimTime::from_ps(400_000));
    let mut bytes = Vec::new();
    assert_eq!(simulation.stream(StreamId::Probe(probe), 0, &mut bytes), 2);
    let mut expected = 125_000_u64.to_le_bytes().to_vec();
    expected.push(1);
    expected.extend(375_000_u64.to_le_bytes());
    expected.push(0);
    assert_eq!(bytes, expected);
}

#[test]
fn a_budget_gives_the_host_control_back() {
    let mut simulation = uno("loop: rjmp loop");
    let status = simulation.run_until(us(1_000_000), Work::new(1_000_000));
    let RunStatus::Budget(at) = status else {
        panic!("{status:?}")
    };
    // A million cycles are 62.5 ms.
    assert!((us(60_000)..us(63_000)).contains(&at), "{at:?}");
}
