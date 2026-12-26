// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! One board and the person in front of it, and the bare chip.

use crate::programs::{blink, echo, serial, EIGHT_N_ONE};
use crate::{assembled, edges_until, load, monitor, monitor_times, run, unos, us};
use eon_prova_engine::firmware::Segment;
use eon_prova_engine::{
    Circuit, ControlValue, Diagnostic, FrameMark, Level, Options, PartSpec, PinRef, RunStatus,
    SimTime, Simulation, StreamId, Work,
};

const BIT: u64 = 9_000_000; // 144 cycles, in picoseconds
const CYCLE: u64 = 62_500;

pub fn uno(source: &str) -> Simulation {
    load(&unos(&[("uno", source)], &[]), &Options::default())
}

pub fn press(simulation: &mut Simulation, value: f64) -> SimTime {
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
fn a_spike_is_no_start_bit() {
    // Holds the line, pulls it down for a moment, and lets go of it.
    let spike = "sbi 0x05, 5\n sbi 0x04, 5\n ldi r16, 200
wait:   dec r16\n brne wait
        cbi 0x05, 5\n sbi 0x05, 5\n cbi 0x04, 5\n cbi 0x05, 5
loop:   rjmp loop";
    let circuit = unos(&[("uno", &echo()), ("other", spike)], &["uno:0 other:13"]);
    let mut simulation = load(&circuit, &Options::default());
    let edges = edges_until(&mut simulation, "uno:0", us(300));
    let levels: Vec<Level> = edges.iter().map(|e| e.1).collect();
    assert_eq!(levels, [Level::Low, Level::High]);
    assert!(edges[1].0 - edges[0].0 <= 2 * CYCLE);
    let typed = type_in(&mut simulation, b"x");
    run(&mut simulation, us(1_000));
    let times = monitor_times(&simulation, "uno");
    assert_eq!(times.iter().map(|b| b.byte).collect::<Vec<_>>(), [b'x']);
    // The byte is not mixed up with the spike before it.
    let answer = times[0].began.since(typed).ps();
    assert!((10 * BIT + 5 * CYCLE..10 * BIT + 20 * CYCLE).contains(&answer));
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
    // The second follows the first without a gap, and every bit is in its place.
    assert_eq!(bytes[1].began.since(bytes[0].began).ps(), 10 * BIT);
    let mut simulation = uno(&source);
    let edges = edges_until(&mut simulation, "uno:1", us(1_000));
    let start = bytes[0].began.ps();
    let bits: Vec<u64> = edges[1..].iter().map(|e| (e.0 - start) / BIT).collect();
    assert!(edges[1..].iter().all(|e| (e.0 - start).is_multiple_of(BIT)));
    assert_eq!(bits, [0, 1, 2, 9, 10, 12, 13, 19]);
}

#[test]
fn the_ninth_bit_is_sent() {
    let source = "ldi r16, 6\n sts 0xc2, r16\n ldi r16, 0x0d\n sts 0xc1, r16
        ldi r18, 0\n sts 0xc6, r18\nloop: rjmp loop";
    let mut simulation = uno(source);
    let edges = edges_until(&mut simulation, "uno:1", us(100));
    // The start bit and eight zeros of 16 cycles each, then a one.
    assert_eq!(edges.len(), 3);
    assert_eq!(edges[2].0 - edges[1].0, 9 * 16 * CYCLE);
}

#[test]
fn the_serial_port_takes_its_pins_from_the_port() {
    // Both pins are outputs and low before the port is switched on.
    let source = echo().replace("start:", "start: sbi 0x0a, 0\n sbi 0x0a, 1\n");
    let mut simulation = uno(&source);
    let edges = edges_until(&mut simulation, "uno:1", us(100));
    let levels: Vec<Level> = edges.iter().map(|e| e.1).collect();
    assert_eq!(levels, [Level::High, Level::Low, Level::High]);
    type_in(&mut simulation, b"ok");
    run(&mut simulation, us(1_000));
    assert_eq!(monitor(&simulation, "uno"), b"ok");
}

#[test]
fn the_monitor_follows_a_clock_that_changes_later() {
    let source = format!(
        "{}
        ldi r16, 0x80\n ldi r17, 3\n sts 0x61, r16\n sts 0x61, r17
        ldi r18, 0x41\n sts 0xc6, r18
loop:   rjmp loop",
        serial(EIGHT_N_ONE)
    );
    let mut simulation = uno(&source);
    run(&mut simulation, us(2_000));
    assert_eq!(monitor(&simulation, "uno"), [0x41]);
}

/// Sends the byte at the end of a program with an odd length.
#[test]
fn the_last_byte_of_an_odd_program_is_there() {
    let source = format!(
        "{} ldi r30, 0\n ldi r31, 1\n lpm r18, Z\n sts 0xc6, r18\nloop: rjmp loop",
        serial(EIGHT_N_ONE)
    );
    let mut circuit = unos(&[("uno", &source)], &[]);
    circuit.programs[0].1.segments.push(Segment {
        address: 0x100,
        bytes: vec![0x41],
    });
    let mut simulation = load(&circuit, &Options::default());
    run(&mut simulation, us(200));
    assert_eq!(monitor(&simulation, "uno"), [0x41]);
}

#[test]
fn the_eeprom_comes_from_the_program_and_survives_a_reset() {
    // Sends the first byte of the EEPROM and puts the next number there.
    let source = format!(
        "{}
        ldi r16, 0\n sts 0x41, r16\n sts 0x42, r16
        sbi 0x1f, 0
        lds r18, 0x40
        sts 0xc6, r18
        inc r18
        sts 0x40, r18
        sbi 0x1f, 2
        sbi 0x1f, 1
loop:   rjmp loop",
        serial(EIGHT_N_ONE)
    );
    let mut circuit = unos(&[("uno", &source)], &[]);
    circuit.programs[0].1.eeprom = Some(vec![7]);
    let mut simulation = load(&circuit, &Options::default());
    run(&mut simulation, us(10_000));
    press(&mut simulation, 1.0);
    run(&mut simulation, us(10_100));
    press(&mut simulation, 0.0);
    run(&mut simulation, us(20_000));
    assert_eq!(monitor(&simulation, "uno"), [7, 8]);
}

#[test]
fn after_a_reset_the_pins_still_read_what_is_on_them() {
    let source = "sbi 0x04, 5\nloop: sbic 0x09, 2\n sbi 0x05, 5\n rjmp loop";
    let circuit = unos(&[("uno", source)], &["uno:2 uno:5V"]);
    let mut simulation = load(&circuit, &Options::default());
    let led = simulation.probe(&PinRef::new("uno", "13"), 100).unwrap();
    run(&mut simulation, us(10));
    press(&mut simulation, 1.0);
    run(&mut simulation, us(20));
    press(&mut simulation, 0.0);
    run(&mut simulation, us(30));
    let mut edges = Vec::new();
    simulation.edges(led, 0, &mut edges);
    let levels: Vec<Level> = edges.iter().map(|e| e.level).collect();
    assert_eq!(levels, [Level::High, Level::Low, Level::High]);
}

#[test]
fn a_board_can_let_another_one_begin_later() {
    // Pin 13 of `a` is low from time 0 on. In cycle 1602 it goes high, and `b` begins with the next cycle.
    let hold = "sbi 0x04, 5\n ldi r16, 200
wait:   nop\n nop\n nop\n nop\n nop
        dec r16\n brne wait
        sbi 0x05, 5
loop:   rjmp loop";
    let source = "sbi 0x04, 5\nloop: sbi 0x03, 5\n rjmp loop";
    let circuit = unos(&[("a", hold), ("b", source)], &["a:13 b:RESET"]);
    let mut simulation = load(&circuit, &Options::default());
    let started = simulation.probe(&PinRef::new("a", "13"), 10).unwrap();
    let edges = edges_until(&mut simulation, "b:13", us(110));
    let mut start = Vec::new();
    simulation.edges(started, 0, &mut start);
    assert_eq!(start.len(), 1);
    assert_eq!(edges[0].0, start[0].at.ps() + (1 + 2) * CYCLE);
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

    // It costs nothing either.
    let mut alone = chip(source, &[]);
    alone.parts.retain(|p| p.id == "chip");
    alone.programs.retain(|(id, _)| id == "chip");
    let mut simulation = load(&alone, &Options::default());
    let status = simulation.run_until(us(1_000_000), Work::new(1_000));
    assert_eq!(status, RunStatus::Reached);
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
