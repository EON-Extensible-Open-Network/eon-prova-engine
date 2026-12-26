// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The meters of a circuit beside what is calculated by hand. A pin has 25 ohms at 5 V, so 225 ohms to ground
//! take 5 V / 250 ohms = 20 mA from it: 4.5 V at the pin, 90 mW. A red LED has 2.0 V at 20 mA and a green one
//! 2.2 V; that is how their models are made.

use crate::golden::{self, load, unos, us};
use crate::run;
use eon_prova_engine::{
    Circuit, ControlValue, Held, MeterReading, Metered, Options, PartSpec, Periods, PinRef, Rhythm,
    SimTime, Simulation, Slice, Span, TraceMode,
};

const REST: &str = "end: rjmp end";

fn ms(n: u64) -> SimTime {
    us(1_000 * n)
}

/// Pin 9 is OC1A. Timer 1 at `prescaler` (the bits of TCCR1B) with these bits of TCCR1A, and OCR1A.
fn timer1(a: u8, b: u8, compare: u16) -> String {
    let [low, high] = compare.to_le_bytes();
    format!(
        "sbi 0x04, 1
        ldi r16, {high}
        sts 0x89, r16
        ldi r16, {low}
        sts 0x88, r16
        ldi r16, {a}
        sts 0x80, r16
        ldi r16, {b}
        sts 0x81, r16
        {REST}"
    )
}

/// Pin 6 is OC0A. Timer 0 with these values of TCCR0A, TCCR0B and OCR0A.
fn timer0(a: u8, b: u8, compare: u8) -> String {
    format!(
        "sbi 0x0a, 6
        ldi r16, {compare}
        out 0x27, r16
        ldi r16, {a}
        out 0x24, r16
        ldi r16, {b}
        out 0x25, r16
        {REST}"
    )
}

/// An Uno, and parts written as `r1 225`, `led1 red` or `b1 button`.
fn circuit(program: &str, parts: &[&str], wires: &[&str]) -> Circuit {
    let mut circuit = unos(&[("uno", program)], wires);
    for part in parts {
        let (id, value) = part.split_once(' ').unwrap();
        circuit.parts.push(if value == "button" {
            PartSpec::new(id, "pushbutton")
        } else if let Ok(ohms) = value.parse::<f64>() {
            PartSpec::new(id, "resistor").with("ohms", ohms)
        } else {
            PartSpec::new(id, "led").with("color", value)
        });
    }
    circuit
}

/// It has meters from the start, and has run until `end`.
fn metered(circuit: &Circuit, window: Span, end: SimTime) -> Simulation {
    let mut simulation = load(circuit, &Options::default());
    simulation.start_meters(window).unwrap();
    run(&mut simulation, end);
    simulation
}

fn number(simulation: &Simulation, name: &str) -> usize {
    let named = |it: &Metered| match it {
        Metered::Element { part, .. } => part == name,
        Metered::Pin(pin) => pin.to_string() == name,
        Metered::Supply(pins) => pins.iter().any(|pin| pin.to_string() == name),
    };
    let place = simulation.meters().iter().position(named);
    place.unwrap_or_else(|| panic!("no {name} in {:?}", simulation.meters()))
}

fn meter(simulation: &Simulation, name: &str) -> MeterReading {
    simulation.meter(number(simulation, name)).unwrap()
}

fn periods(reading: &MeterReading) -> Periods {
    match reading.rhythm {
        Rhythm::Periodic(periods) => periods,
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn near(found: f64, right: f64, within: f64) {
    let far = (found - right).abs();
    assert!(far <= within * right.abs(), "{found} is not {right}");
}

/// What is given and what is taken, now and in the window, come from different meters. They agree within one
/// part in a thousand million, or a nanowatt.
#[track_caller]
fn balanced(simulation: &Simulation) {
    let power = simulation.power().unwrap();
    for (gives, takes) in [
        (power.gives, power.takes),
        (power.mean_gives, power.mean_takes),
    ] {
        assert!((gives - takes).abs() <= 1e-9 * gives.max(1.0), "{power:?}");
    }
}

const RESISTOR: [&str; 2] = ["uno:9 r1:1", "r1:2 uno:GND"];

#[test]
fn blink_takes_half_of_the_time_half_of_the_current() {
    // OC1A toggles every 15 625 clocks of 16 MHz / 1024, which is 1 s: off from 0 to 1 s, on to 2 s, and so on.
    // The timer begins somewhere in its first clock of 64 us, and so everything is up to that much early.
    let program = timer1(0x40, 0x0d, 15_624);
    let circuit = circuit(&program, &["r1 225"], &RESISTOR);
    let simulation = metered(&circuit, Simulation::METER_WINDOW, ms(9_500));
    let r1 = meter(&simulation, "r1");
    // On for the last half second.
    near(r1.amps, 0.02, 1e-9);
    near(r1.volts, 4.5, 1e-9);
    assert_eq!(r1.held, Held::Firmly);
    // On from 1 to 2, 3 to 4, 5 to 6, 7 to 8 and 9 to 9.5 s: 4.5 s of 20 mA and of 90 mW.
    assert_eq!((r1.total.from, r1.total.to), (SimTime::ZERO, ms(9_500)));
    near(r1.total.coulombs, 0.09, 64e-6 / 4.5);
    near(r1.total.takes, 0.405, 64e-6 / 4.5);
    // The last 100 slices of 40 ms end at 9.48 s. On from 5.48 to 6, 7 to 8 and 9 to 9.48 s: 2 of 4 s.
    assert_eq!((r1.window.from, r1.window.to), (ms(5_480), ms(9_480)));
    near(r1.window.amps().unwrap(), 0.01, 1e-9);
    near(r1.window.watts_taken().unwrap(), 0.045, 1e-9);
    assert!(r1.window.lowest.abs() < 1e-12);
    near(r1.window.highest, 0.02, 1e-9);
    // It has gone on at 1, 3, 5, 7 and 9 s. Two of the periods have begun in the last 4 s.
    let rhythm = periods(&r1);
    assert_eq!(rhythm.period, Span::from_secs(2));
    assert_eq!(rhythm.on, Span::from_secs(1));
    assert_eq!((rhythm.periods, rhythm.of), (2, 2));
    near(rhythm.hertz(), 0.5, 1e-12);
    near(rhythm.amps, 0.01, 1e-9);
    near(rhythm.watts_taken, 0.045, 1e-9);

    // The pin gives the same current, at 4.5 V, and ground takes it, at 0 V.
    let pin = meter(&simulation, "uno:9");
    near(pin.amps, 0.02, 1e-9);
    near(pin.window.watts_given().unwrap(), 0.045, 1e-9);
    assert_eq!(periods(&pin).period, Span::from_secs(2));
    let ground = meter(&simulation, "uno:GND.1");
    near(ground.amps, -0.02, 1e-9);
    near(ground.window.amps().unwrap(), -0.01, 1e-9);
    assert_eq!(ground.window.watts_taken(), Some(0.0));
    assert_eq!(periods(&ground).on, Span::from_secs(1));
    balanced(&simulation);
    near(simulation.power().unwrap().mean_gives, 0.045, 1e-9);

    // The curve of 100 slices, and of the 20 ms since. The pin goes on at 9 s or up to 64 us before, in slice 87.
    let mut curve: Vec<Slice> = Vec::new();
    simulation.curve(number(&simulation, "r1"), &mut curve);
    assert_eq!(curve.len(), 101);
    assert_eq!((curve[87].from, curve[87].to), (ms(8_960), ms(9_000)));
    assert!(curve[86].highest.abs() < 1e-12 && curve[87].lowest.abs() < 1e-12);
    assert!(curve[87].amps < 0.02 * 64e-6 / 0.04);
    near(curve[88].lowest, 0.02, 1e-9);
    near(curve[88].amps, 0.02, 1e-9);
    assert_eq!((curve[100].from, curve[100].to), (ms(9_480), ms(9_500)));
}

#[test]
fn a_pin_with_pwm_of_490_hertz() {
    // analogWrite(9, 128): phase correct with 8 bits at 16 MHz / 64. One period is 510 clocks of 4 us, 2.04 ms,
    // and the pin is high while the counter is below 128, up and down: 256 clocks, 1.024 ms.
    let circuit = circuit(&timer1(0x81, 0x03, 128), &["r1 225"], &RESISTOR);
    let simulation = metered(&circuit, Span::from_secs(1), ms(1_100));
    for name in ["r1", "uno:9", "uno:GND.1"] {
        let reading = meter(&simulation, name);
        let rhythm = periods(&reading);
        assert_eq!(rhythm.period, Span::from_us(2_040), "{name}");
        assert_eq!(rhythm.on, Span::from_us(1_024), "{name}");
        assert_eq!((rhythm.periods, rhythm.of), (16, 16));
        near(rhythm.amps.abs(), 0.02 * 256.0 / 510.0, 1e-9);
        // 1 s has 490.2 periods; the part of one at the ends is less than a thousandth.
        near(
            reading.window.amps().unwrap().abs(),
            0.02 * 256.0 / 510.0,
            1e-3,
        );
    }
    // 90 mW for 256 of 510 clocks.
    near(
        periods(&meter(&simulation, "r1")).watts_taken,
        0.09 * 256.0 / 510.0,
        1e-9,
    );
    balanced(&simulation);
    // Every slice of 10 ms has both ends.
    let mut curve = Vec::new();
    simulation.curve(number(&simulation, "r1"), &mut curve);
    for slice in &curve {
        assert!(slice.lowest.abs() < 1e-12, "{slice:?}");
        near(slice.highest, 0.02, 1e-9);
    }
}

#[test]
fn a_pin_with_pwm_of_980_hertz_and_faster_ones() {
    let wires = ["uno:6 r1:1", "r1:2 uno:GND"];
    // analogWrite(6, 63): fast PWM at 16 MHz / 64, 256 clocks of 4 us are 1.024 ms. How long it is high is for the
    // chip to say (64 of them by the datasheet, 63 as it is simulated: F27 in docs/architecture.md), so that
    // comes from a probe.
    let slow = timer0(0x83, 0x03, 63);
    // The same without a prescaler: 256 clocks of 62.5 ns are 16 us.
    let fast = timer0(0x83, 0x01, 63);
    // OC0A toggles at every eighth clock: 1 MHz. A chip can do 8 MHz, but as it is simulated an edge comes at the end
    // of an instruction (D10), and with 0 there is none (F31). 8 MHz are in the kernel's own tests.
    let toggle = timer0(0x42, 0x01, 7);
    for (program, end, period) in [
        (slow, 150, 1_024_000_000),
        (fast, 30, 16_000_000),
        (toggle, 10, 1_000_000),
    ] {
        let circuit = circuit(&program, &["r1 225"], &wires);
        let mut simulation = load(&circuit, &Options::default());
        simulation.start_meters(Span::from_ms(100)).unwrap();
        let probe = simulation.probe(&PinRef::new("uno", "6"), 6).unwrap();
        run(&mut simulation, ms(end));
        let mut edges = Vec::new();
        simulation.edges(probe, 0, &mut edges);
        let up = edges.iter().position(|edge| edge.level.is_high()).unwrap();
        let on = edges[up + 1].at.since(edges[up].at);
        assert_eq!(edges[up + 2].at.since(edges[up].at), Span::from_ps(period));

        let r1 = meter(&simulation, "r1");
        let rhythm = periods(&r1);
        assert_eq!((rhythm.period, rhythm.on), (Span::from_ps(period), on));
        near(rhythm.amps, 0.02 * rhythm.share(), 1e-9);
        near(rhythm.watts_taken, 0.09 * rhythm.share(), 1e-9);
        // Less than a period at each end of the window, and the few cycles before the timer starts.
        let ends = 2.0 * period as f64 / 1e12 + 1e-6;
        let far = r1.window.coulombs - 0.02 * rhythm.share() * r1.window.seconds();
        assert!(far.abs() < 0.02 * ends, "{far}");
        balanced(&simulation);
    }
}

const HIGH: &str = "sbi 0x04, 1\n sbi 0x05, 1\n end: rjmp end";
const LOW: &str = "sbi 0x04, 1\n end: rjmp end";

#[test]
fn a_steady_led() {
    // 20 mA: 0.5 V in the pin, 2.0 V in the LED, so 2.5 V for 125 ohms.
    let wires = ["uno:9 r1:1", "r1:2 led1:A", "led1:C uno:GND"];
    let circuit = circuit(HIGH, &["r1 125", "led1 red"], &wires);
    let simulation = metered(&circuit, Span::from_ms(100), ms(150));
    for (name, volts, amps, gives) in [
        ("uno:9", 4.5, 0.02, 0.09),
        ("r1", 2.5, 0.02, -0.05),
        ("led1", 2.0, 0.02, -0.04),
        ("uno:GND.1", 0.0, -0.02, 0.0),
    ] {
        let reading = meter(&simulation, name);
        near(reading.volts, volts, 1e-3);
        near(reading.amps, amps, 1e-3);
        near(reading.window.amps().unwrap(), amps, 1e-3);
        let window = reading.window;
        let watts = window.watts_given().unwrap() - window.watts_taken().unwrap();
        near(watts, gives, 2e-3);
        assert_eq!(reading.rhythm, Rhythm::Steady, "{name}");
    }
    balanced(&simulation);
    // The board uses power itself, and nobody knows how much.
    assert_eq!(simulation.power().unwrap().unknown, ["uno"]);
}

#[test]
fn a_pin_that_takes() {
    // From 5 V over the same resistor and LED into a low pin.
    let wires = ["uno:5V r1:1", "r1:2 led1:A", "led1:C uno:9"];
    let circuit = circuit(LOW, &["r1 125", "led1 red"], &wires);
    let simulation = metered(&circuit, Span::from_ms(100), ms(150));
    // The supply gives 5 V and 20 mA. The pin is at 0.5 V, and of the 100 mW 10 end in it.
    let supply = meter(&simulation, "uno:5V");
    near(supply.amps, 0.02, 1e-3);
    near(supply.window.watts_given().unwrap(), 0.1, 1e-3);
    let pin = meter(&simulation, "uno:9");
    near(pin.volts, 0.5, 1e-3);
    near(pin.amps, -0.02, 1e-3);
    near(pin.window.watts_taken().unwrap(), 0.01, 2e-3);
    assert_eq!(pin.window.watts_given(), Some(0.0));
    let power = simulation.power().unwrap();
    near(power.gives, 0.1, 1e-3);
    balanced(&simulation);
}

#[test]
fn two_leds_on_one_pin() {
    // 20 mA each: 40 mA from the pin, which is at 4.0 V then. 2.0 V are left for 100 ohms, 1.8 V for 90 ohms.
    let wires = [
        "uno:9 r1:1",
        "r1:2 led1:A",
        "led1:C uno:GND.1",
        "uno:9 r2:1",
        "r2:2 led2:A",
        "led2:C uno:GND.2",
    ];
    let parts = ["r1 100", "led1 red", "r2 90", "led2 green"];
    let simulation = metered(&circuit(HIGH, &parts, &wires), Span::from_ms(100), ms(150));
    let takes = |name| meter(&simulation, name).window.watts_taken().unwrap();
    near(takes("r1"), 0.04, 2e-3);
    near(takes("led1"), 0.04, 2e-3);
    near(takes("r2"), 0.036, 2e-3);
    near(takes("led2"), 0.044, 2e-3);
    let pin = meter(&simulation, "uno:9");
    near(pin.amps, 0.04, 1e-3);
    near(pin.window.watts_given().unwrap(), 0.16, 1e-3);
    // Both ground pins are one piece of metal and one meter.
    let ground = meter(&simulation, "uno:GND.2");
    near(ground.amps, -0.04, 1e-3);
    let pins = ["GND.1", "GND.2"].map(|pin| PinRef::new("uno", pin));
    assert!(simulation.meters().contains(&Metered::Supply(pins.into())));
    assert_eq!(simulation.meters().len(), 6);
    balanced(&simulation);
}

#[test]
fn an_element_that_carries_nothing() {
    // An LED without a wire, and an open button that has 5 V between its ends.
    let wires = ["uno:5V b1:1.l", "b1:2.l r1:1", "r1:2 uno:GND"];
    let circuit = circuit(REST, &["b1 button", "r1 1000", "led1 red"], &wires);
    let mut simulation = metered(&circuit, Span::from_ms(100), ms(150));
    for (name, volts) in [("b1", 5.0), ("r1", 0.0), ("led1", 0.0)] {
        let reading = meter(&simulation, name);
        assert!((reading.volts - volts).abs() < 1e-6, "{name}: {reading:?}");
        // The solver has 1 pA for each volt.
        assert!(reading.window.highest < 1e-11, "{name}: {reading:?}");
        assert!(reading.window.watts_taken().unwrap() < 1e-10);
        assert_eq!(reading.rhythm, Rhythm::Steady);
    }
    // Nothing holds an LED that is not wired: its volts are no measurement.
    assert_eq!(meter(&simulation, "led1").held, Held::Not);
    assert_eq!(meter(&simulation, "b1").held, Held::Firmly);
    // Closed it has 0.1 ohm: 5 V over 1000.1 ohms.
    let button = simulation.control("b1", "pressed").unwrap();
    simulation.input(button, ControlValue::Number(1.0)).unwrap();
    run(&mut simulation, ms(151));
    let amps = 5.0 / 1_000.1;
    near(meter(&simulation, "b1").amps, amps, 1e-9);
    near(meter(&simulation, "b1").volts, amps * 0.1, 1e-6);
    near(meter(&simulation, "uno:5V").amps, amps, 1e-9);
    // For the last millisecond.
    near(meter(&simulation, "r1").total.coulombs, amps * 1e-3, 1e-5);
    balanced(&simulation);
}

#[test]
fn outputs_that_fight_give_and_take() {
    // 8 high and 9 low on one wire: 100 mA at 2.5 V. All of the 250 mW that pin 8 gives end in pin 9.
    let program = "ldi r16, 1\n out 0x05, r16\n ldi r16, 3\n out 0x04, r16\n end: rjmp end";
    let circuit = circuit(program, &[], &["uno:8 uno:9"]);
    let simulation = metered(&circuit, Span::from_ms(100), ms(2));
    let (high, low) = (meter(&simulation, "uno:8"), meter(&simulation, "uno:9"));
    near(high.volts, 2.5, 1e-9);
    near(high.amps, 0.1, 1e-9);
    near(low.amps, -0.1, 1e-9);
    let power = simulation.power().unwrap();
    near(power.gives, 0.25, 1e-9);
    near(power.takes, 0.25, 1e-9);
}

#[test]
fn a_pin_straight_on_a_supply() {
    // Pin 9 high on ground: 5 V over its 25 ohms. Nothing outside the chip takes power.
    let simulation = metered(
        &circuit(HIGH, &[], &["uno:9 uno:GND"]),
        Span::from_ms(100),
        ms(2),
    );
    near(meter(&simulation, "uno:9").amps, 0.2, 1e-9);
    near(meter(&simulation, "uno:GND.1").amps, -0.2, 1e-9);
    assert!(simulation.power().unwrap().gives.abs() < 1e-12);
}

#[test]
fn two_boards_on_one_ground_and_a_group_of_its_own() {
    // Pin 9 of `a` gives 20 mA on PWM; that of `b` is high and gives 20 mA; from 5 V of `a` go 10 mA over 500 ohms.
    // The three have nothing in common but ground, and are simulated one after the other.
    let pwm = timer1(0x81, 0x03, 128);
    let wires = [
        "a:9 r1:1",
        "r1:2 a:GND.1",
        "b:9 r2:1",
        "r2:2 b:GND.1",
        "a:GND.2 b:GND.2",
        "a:5V r3:1",
        "r3:2 b:GND.3",
    ];
    let mut both = unos(&[("a", &pwm), ("b", HIGH)], &wires);
    for (id, ohms) in [("r1", 225.0), ("r2", 225.0), ("r3", 500.0)] {
        both.parts
            .push(PartSpec::new(id, "resistor").with("ohms", ohms));
    }
    let simulation = metered(&both, Span::from_ms(100), ms(150));
    assert_eq!(simulation.groups(), 3);
    let grounds = ["a:GND.1", "a:GND.2", "b:GND.1", "b:GND.2", "b:GND.3"];
    let grounds = grounds.map(|pin| {
        let (part, pin) = pin.split_once(':').unwrap();
        PinRef::new(part, pin)
    });
    assert!(simulation
        .meters()
        .contains(&Metered::Supply(grounds.into())));
    let ground = meter(&simulation, "b:GND.3");
    near(ground.window.lowest, -0.05, 1e-9);
    near(ground.window.highest, -0.03, 1e-9);
    // More is on, not less, for 256 of 510 clocks.
    let rhythm = periods(&ground);
    assert_eq!(
        (rhythm.period, rhythm.on),
        (Span::from_us(2_040), Span::from_us(1_024))
    );
    near(rhythm.amps, -0.03 - 0.02 * 256.0 / 510.0, 1e-9);
    assert_eq!(simulation.power().unwrap().unknown, ["a", "b"]);
    balanced(&simulation);

    // As one group they say the same.
    let options = Options {
        one_group: true,
        ..Options::default()
    };
    let mut one = load(&both, &options);
    one.start_meters(Span::from_ms(100)).unwrap();
    run(&mut one, ms(150));
    near(
        meter(&one, "b:GND.3").total.coulombs,
        ground.total.coulombs,
        1e-12,
    );
    assert_eq!(meter(&one, "b:GND.3").window.from, ground.window.from);
}

#[test]
fn a_chip_beside_a_board_gives_and_takes_too() {
    // The gate says high through 50 ohms into 200: 20 mA at 4 V. It takes them from 5 V.
    let wires = [
        "uno:9 gate:IN",
        "gate:OUT r1:1",
        "r1:2 uno:GND",
        "gate:VCC uno:5V",
        "gate:GND uno:GND",
    ];
    let mut circuit = circuit(HIGH, &["r1 200"], &wires);
    circuit.parts.push(PartSpec::new("gate", "buffer"));
    let simulation = metered(&circuit, Span::from_ms(100), ms(150));
    near(
        meter(&simulation, "gate:OUT").window.watts_given().unwrap(),
        0.08,
        1e-9,
    );
    near(meter(&simulation, "gate:VCC").amps, -0.02, 1e-9);
    near(
        meter(&simulation, "uno:5V").window.watts_given().unwrap(),
        0.1,
        1e-9,
    );
    // 100 mW from the board and 80 from the gate; the gate takes 100 and the resistor 80.
    let power = simulation.power().unwrap();
    near(power.gives, 0.18, 1e-9);
    balanced(&simulation);
}

#[test]
fn meters_change_nothing_and_are_only_there_when_asked_for() {
    let blinks = timer1(0x40, 0x09, 7_999);
    let pwm = timer1(0x81, 0x01, 77);
    let small = |program: &str| circuit(program, &["r1 225"], &RESISTOR);
    for (circuit, end) in [
        (golden::circuit(), golden::END),
        (small(&blinks), ms(40)),
        (small(&pwm), ms(40)),
    ] {
        let options = Options {
            trace: TraceMode::Hash,
            ..Options::default()
        };
        let mut plain = load(&circuit, &options);
        run(&mut plain, end);
        assert_eq!(
            (plain.meters(), plain.meter(0), plain.power()),
            (&[][..], None, None)
        );

        let mut metered = load(&circuit, &options);
        metered.start_meters(Span::from_ms(100)).unwrap();
        assert!(!metered.meters().is_empty());
        let mut cut = metered.try_clone().unwrap();
        run(&mut metered, end);
        assert_eq!(metered.trace_hash(), plain.trace_hash());
        assert_eq!(metered.diagnostics(), plain.diagnostics());

        // In uneven slices, with a reader, and ended before the end.
        let mut to = SimTime::ZERO;
        let mut readings = Vec::new();
        for step in (1..).map(|n| Span::from_us(100 + 37 * n)) {
            to = to.after(step).min(end);
            run(&mut cut, to);
            readings.extend((0..cut.meters().len()).map(|n| cut.meter(n).unwrap()));
            if to == end {
                break;
            }
        }
        for (n, last) in readings[readings.len() - cut.meters().len()..]
            .iter()
            .enumerate()
        {
            assert_eq!(
                format!("{last:?}"),
                format!("{:?}", metered.meter(n).unwrap())
            );
        }
        cut.stop_meters();
        assert_eq!(
            (cut.meters(), cut.meter(0), cut.power()),
            (&[][..], None, None)
        );
        assert_eq!(cut.trace_hash(), plain.trace_hash());
    }
}
