// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Parts with resistors, switches, junctions and sources between their pins.

use crate::toys::{self, counter, pin, power, powered, wire, Random, Walker, OUTPUT};
use eon_prova_kernel::{
    Behaviour, Causes, Conductor, ControlValue, Ctx, Delay, Diagnostic, ElementSpec, Fault, Heat,
    Held, Junction, Kernel, LoadError, Netlist, Options, PartSpec, PinRef, PinRole, RunStatus,
    TraceMode, Work,
};
use eon_prova_time::{Freq, SimTime, Span};

const LED: Conductor = Conductor::Junction(Junction {
    saturation: 1e-20,
    emission: 1.8,
    ohms: 2.0,
    breakdown: None,
});

fn element(a: u16, b: u16, what: Conductor) -> ElementSpec {
    ElementSpec::new(what, a, b)
}

fn two(id: &str, what: Conductor) -> PartSpec {
    let pins = ["a", "b"].map(|name| pin(name, PinRole::Io, None));
    PartSpec::metal(id, pins.into(), vec![]).elements(vec![element(0, 1, what)])
}

fn ohms(id: &str, ohms: f64) -> PartSpec {
    two(id, Conductor::Resistor(ohms))
}

fn kernel(parts: Vec<PartSpec>, wires: &[(&str, &str)]) -> Kernel {
    let mut wires: Vec<_> = wires.iter().map(|&(a, b)| wire(a, b)).collect();
    for part in ["count", "other"] {
        if wires.iter().any(|w| w.0.part == part || w.1.part == part) {
            wires.extend(powered(part));
        }
    }
    let netlist = Netlist {
        parts,
        wires,
        ..Netlist::default()
    };
    Kernel::new(netlist, &Options::default()).unwrap()
}

fn us(n: u64) -> SimTime {
    SimTime::ZERO.after(Span::from_us(n))
}

fn run(kernel: &mut Kernel, to: SimTime) {
    assert_eq!(
        kernel.run_until(to, Work::new(u64::MAX)),
        RunStatus::Reached
    );
}

fn volts(kernel: &Kernel, part: &str, pin: &str) -> (f64, Held) {
    let part = kernel.part(part).unwrap();
    let net = kernel.net(part, kernel.pin(part, pin).unwrap()).unwrap();
    let net = kernel.net_volts(net);
    (net.volts, net.held)
}

fn pin_amps(kernel: &Kernel, part: &str, pin: &str) -> Option<f64> {
    let part = kernel.part(part).unwrap();
    kernel.pin_amps(part, kernel.pin(part, pin).unwrap())
}

fn turn(kernel: &mut Kernel, part: &str, value: f64) {
    let part = kernel.part(part).unwrap();
    kernel.input(part, 0, ControlValue::Number(value)).unwrap();
}

fn codes(kernel: &Kernel) -> Vec<&'static str> {
    kernel.diagnostics().iter().map(|d| d.what.code).collect()
}

fn near(found: f64, right: f64) {
    let far = (found - right).abs();
    assert!(far <= 1e-9 + 1e-6 * right.abs(), "{found}, not {right}");
}

#[test]
fn a_divider() {
    let wires = [
        ("power:5V", "r1:a"),
        ("r1:b", "r2:a"),
        ("r2:b", "power:GND"),
    ];
    let mut kernel = kernel(vec![power(), ohms("r1", 1e3), ohms("r2", 4e3)], &wires);
    assert_eq!(volts(&kernel, "r1", "b"), (0.0, Held::Not));
    run(&mut kernel, us(3));
    let (v, held) = volts(&kernel, "r2", "a");
    near(v, 4.0);
    assert_eq!(held, Held::Firmly);
    assert_eq!(volts(&kernel, "r1", "a"), (5.0, Held::Firmly));
    for (part, pin, amps) in [
        ("power", "5V", 1e-3),
        ("r1", "a", -1e-3),
        ("r1", "b", 1e-3),
        ("r2", "a", -1e-3),
        ("r2", "b", 1e-3),
        ("power", "GND", -1e-3),
    ] {
        near(pin_amps(&kernel, part, pin).unwrap(), amps);
    }
    let r2 = kernel.part("r2").unwrap();
    let read = kernel.element(r2, 0).unwrap();
    near(read.amps, 1e-3);
    assert_eq!(read.at, us(3));
    near(read.amp_seconds * 1e9, 3.0);
    assert_eq!(kernel.element(r2, 1), None);
    assert_eq!(kernel.around(r2), [kernel.part("r1").unwrap(), r2]);
    assert_eq!(kernel.groups(), 1);
}

/// A pin of the part `count` that its control sets.
fn driven(what: Vec<PartSpec>, wires: &[(&str, &str)]) -> Kernel {
    let mut parts = vec![power(), counter("count")];
    parts.extend(what);
    kernel(parts, wires)
}

#[test]
fn a_pin_with_resistor_and_led() {
    let wires = [
        ("count:out", "r:a"),
        ("r:b", "led:a"),
        ("led:b", "power:GND"),
    ];
    let mut kernel = driven(vec![ohms("r", 220.0), two("led", LED)], &wires);
    run(&mut kernel, us(1));
    assert_eq!(volts(&kernel, "led", "a").1, Held::Barely);
    turn(&mut kernel, "count", 1.0);
    run(&mut kernel, us(2));
    let (v, held) = volts(&kernel, "led", "a");
    assert_eq!(held, Held::Firmly);
    let amps = pin_amps(&kernel, "count", "out").unwrap();
    near(amps, (5.0 - v) / (220.0 + 25.0));
    // Bisection of 5 V = 247 ohm * i + 1.8 * V_T * ln(1 + i / 1e-20).
    near(amps, 0.012_390_287_172_661_8);
    // What the pin gives comes out of the supply pin.
    near(pin_amps(&kernel, "count", "VCC").unwrap(), -amps);
    near(pin_amps(&kernel, "power", "5V").unwrap(), amps);
    near(pin_amps(&kernel, "power", "GND").unwrap(), -amps);
    assert_eq!(codes(&kernel), [Diagnostic::FLOATING_INPUT; 0]);
}

#[test]
fn a_resistor_to_ground_ends_floating() {
    for held in [false, true] {
        let mut wires = vec![("count:out", "other:in"), ("count:in", "r:a")];
        if held {
            wires.push(("r:b", "power:GND"));
        }
        let parts = vec![ohms("r", 1e4), counter("other")];
        let mut kernel = driven(parts, &wires);
        turn(&mut kernel, "count", 1.0);
        run(&mut kernel, us(20_000));
        let floating = codes(&kernel).contains(&Diagnostic::FLOATING_INPUT);
        assert_eq!(floating, !held);
    }
}

/// A push button or a slide: a switch, and a resistor between its other pins.
#[derive(Clone)]
struct Knob;

impl Behaviour for Knob {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.control(0) {
            let at = ctx.control(0);
            ctx.set_element(0, at, Delay::MIN);
            ctx.set_element(1, 1e4 * at, Delay::MIN);
            ctx.set_element(2, 1e4 * (1.0 - at), Delay::MIN);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(Knob)
    }
}

fn knob() -> PartSpec {
    let pins = ["1", "2", "low", "slide", "high"].map(|name| pin(name, PinRole::Io, None));
    let switch = Conductor::Switch {
        ohms: 0.01,
        closed: false,
    };
    PartSpec::behaviour("knob", pins.into(), Box::new(Knob))
        .controls(vec![0.0])
        .elements(vec![
            element(0, 1, switch),
            element(2, 3, Conductor::Resistor(0.0)),
            element(3, 4, Conductor::Resistor(1e4)),
        ])
}

#[test]
fn a_control_changes_a_switch_and_a_slide() {
    let wires = [
        ("knob:1", "power:GND"),
        ("knob:2", "count:in"),
        ("count:in", "r:a"),
        ("r:b", "power:5V"),
        ("knob:low", "power:GND"),
        ("knob:high", "power:5V"),
    ];
    let mut kernel = driven(vec![ohms("r", 1e4), knob()], &wires);
    run(&mut kernel, us(1));
    near(volts(&kernel, "count", "in").0, 5.0);
    for (now, at) in (1..).zip([0.3, 0.0, 1.0, 0.75]) {
        turn(&mut kernel, "knob", at);
        run(&mut kernel, us(now * 10));
        let (v, _) = volts(&kernel, "knob", "slide");
        assert!((v - 5.0 * at).abs() < 1e-5, "{v} at {at}");
        let pressed = volts(&kernel, "count", "in").0;
        assert!(if at > 0.0 {
            pressed < 1e-4
        } else {
            pressed > 4.99
        });
    }
    // The button was open at the start and once again.
    let mut bytes = Vec::new();
    kernel.serial(kernel.part("count").unwrap(), 0, 0, &mut bytes);
    assert_eq!(bytes, [1, 2]);
    // A value that is no number is ignored, one out of range is not.
    turn(&mut kernel, "knob", -1e300);
    run(&mut kernel, us(100));
    assert!(volts(&kernel, "knob", "slide").0.abs() < 1e-5);
}

/// High for 3 of 10 us.
#[derive(Clone)]
struct Pwm;

impl Behaviour for Pwm {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>) {
        if why.timer(1) {
            ctx.drive(0, toys::drive(false, OUTPUT), Delay::MIN);
        } else {
            ctx.drive(0, toys::drive(true, OUTPUT), Delay::MIN);
            ctx.wake(1, Delay::new(Span::from_us(3)));
            ctx.wake(0, Delay::new(Span::from_us(10)));
        }
    }

    fn boxed_clone(&self) -> Box<dyn Behaviour> {
        Box::new(Pwm)
    }
}

fn pwm(resistor: f64, most_amps: f64) -> Kernel {
    // It does not read its own pin, or it would react to it.
    let mut pins = vec![pin("out", PinRole::Io, None)];
    pins.extend(toys::supplies());
    let part = PartSpec::behaviour("count", pins, Box::new(Pwm)).most_amps(0.04);
    let led = ElementSpec {
        most_amps: Some(most_amps),
        ..element(0, 1, LED)
    };
    let led = two("led", LED).elements(vec![led]);
    let wires = [
        ("count:out", "r:a"),
        ("r:b", "led:a"),
        ("led:b", "power:GND"),
    ];
    kernel(vec![power(), part, ohms("r", resistor), led], &wires)
}

#[test]
fn a_pin_straight_against_a_supply() {
    let mut pins = vec![pin("out", PinRole::Io, None)];
    pins.extend(toys::supplies());
    for (rail, at) in [("power:GND", 1), ("power:5V", 3_001)] {
        let part = PartSpec::behaviour("count", pins.clone(), Box::new(Pwm)).most_amps(0.04);
        let mut kernel = kernel(vec![power(), part], &[("count:out", rail)]);
        run(&mut kernel, us(50));
        assert_eq!(codes(&kernel), [Diagnostic::PIN_OVER_CURRENT]);
        let raised = &kernel.diagnostics()[0];
        assert_eq!(raised.at, SimTime::ZERO.after(Span::from_ns(at)));
        assert_eq!(raised.what.pins[..], [0]);
        near(raised.what.values[0], 0.2);
        assert_eq!(raised.what.values[1..], [0.04]);
    }
}

#[test]
fn the_mean_current_on_pwm_is_exact() {
    let mut kernel = pwm(220.0, 0.02);
    let led = kernel.part("led").unwrap();
    // The first period begins 1 ns late, as every answer does.
    let ns = |n: u64| SimTime::ZERO.after(Span::from_ns(n));
    run(&mut kernel, ns(2_000));
    let on = kernel.element(led, 0).unwrap();
    assert!(on.amps > 0.01 && on.amps < 0.014);
    run(&mut kernel, ns(1_000_001));
    let sum = kernel.element(led, 0).unwrap().amp_seconds;
    // 100 times 3 us, to the picosecond. While it is low 25 ohms hold it at 0 V.
    near(sum / on.amps * 1e4, 3.0);
    // The current when it is on is too much for the pin and the mean is not too much for the LED, or
    // the other way round.
    run(&mut kernel, us(50_000));
    assert_eq!(codes(&kernel), [Diagnostic::FLOATING_INPUT; 0]);
    let mut kernel = pwm(10.0, 0.05);
    run(&mut kernel, us(50_000));
    assert_eq!(codes(&kernel), [Diagnostic::PIN_OVER_CURRENT]);
    let raised = &kernel.diagnostics()[0];
    assert_eq!((raised.at, raised.what.pins[..].to_vec()), (ns(1), vec![0]));
    assert!(raised.what.values[0] > 0.08 && raised.what.values[1..] == [0.04]);
    let mut kernel = pwm(220.0, 0.003);
    run(&mut kernel, us(50_000));
    assert_eq!(codes(&kernel), [Diagnostic::LED_OVER_CURRENT]);
    let raised = &kernel.diagnostics()[0];
    assert_eq!((raised.count, &raised.what.pins[..]), (1, &[0, 1][..]));
    assert!((raised.what.values[0] / on.amps - 0.3).abs() < 1e-3);
}

/// The pin gives 5 V for 3 us of 10 us. The peak is never told, the mean is: just over what is allowed and
/// not just under it.
#[test]
fn a_resistor_and_a_contact_are_watched_by_their_mean() {
    let run_with = |what, amps, heat| {
        let mut pins = vec![pin("out", PinRole::Io, None)];
        pins.extend(toys::supplies());
        let part = PartSpec::behaviour("count", pins, Box::new(Pwm));
        let load = ElementSpec {
            most_amps: amps,
            most_heat: heat,
            ..element(0, 1, what)
        };
        let load = two("load", what).elements(vec![load]);
        let wires = [("count:out", "load:a"), ("load:b", "power:GND")];
        let mut kernel = kernel(vec![power(), part, load], &wires);
        run(&mut kernel, us(100_000));
        let raised = kernel.diagnostics().iter();
        let found: Vec<_> = raised.map(|r| (r.what.code, r.count)).collect();
        let values = kernel.diagnostics().first().map(|r| r.what.values.clone());
        (found, values.unwrap_or_default())
    };
    let (power, current) = (Diagnostic::PART_OVER_POWER, Diagnostic::PART_OVER_CURRENT);
    // 25 ohms of the pin and 100: 40 mA, so 160 mW while it is on and 48 mW as a mean.
    let resistor = Conductor::Resistor(100.0);
    for (watts, ohms, codes) in [
        (0.0482, 100.0, vec![]),
        (0.0478, 100.0, vec![(power, 1)]),
        // It is half of a wiper's track, whose other half carries nothing.
        (0.0964, 200.0, vec![]),
        (0.0956, 200.0, vec![(power, 1)]),
    ] {
        let (found, values) = run_with(resistor, None, Some(Heat { watts, ohms }));
        assert_eq!(found, codes, "{watts} {ohms}");
        if !codes.is_empty() {
            assert!((values[0] / (0.04 * 0.04 * ohms * 0.3) - 1.0).abs() < 1e-3);
            assert_eq!(values[1..], [watts]);
        }
    }
    let contact = Conductor::Switch {
        ohms: 100.0,
        closed: true,
    };
    assert_eq!(run_with(contact, Some(0.0121), None).0, []);
    let (found, values) = run_with(contact, Some(0.0119), None);
    assert_eq!(found, [(current, 1)]);
    assert!((values[0] / 0.012 - 1.0).abs() < 1e-3);
}

/// 5 V for 3 us and 0 V for 7 us against 1.5 V: no current as a mean, and 10.5 mA whatever its direction.
#[test]
fn the_direction_of_a_current_does_not_help_a_contact() {
    for (most, over) in [(0.0106, 0), (0.0104, 1)] {
        let mut pins = vec![pin("out", PinRole::Io, None)];
        pins.extend(toys::supplies());
        let part = PartSpec::behaviour("count", pins, Box::new(Pwm));
        let contact = Conductor::Switch {
            ohms: 175.0,
            closed: true,
        };
        let load = ElementSpec {
            most_amps: Some(most),
            ..element(0, 1, contact)
        };
        let load = two("load", contact).elements(vec![load]);
        let middle = Conductor::Source {
            volts: 1.5,
            ohms: 0.0,
        };
        let wires = [
            ("count:out", "load:a"),
            ("load:b", "middle:a"),
            ("middle:b", "power:GND"),
        ];
        let mut kernel = kernel(vec![power(), part, load, two("middle", middle)], &wires);
        run(&mut kernel, us(100_000));
        let load = kernel.part("load").unwrap();
        let flowed = kernel.element(load, 0).unwrap().amp_seconds;
        assert!(flowed.abs() < 1e-7, "{flowed}");
        assert_eq!(kernel.diagnostics().len(), over, "{most}");
    }
}

/// What it stands exactly is not too much, and neither is what stands nothing without a current.
#[test]
fn exactly_the_maximum_is_not_over_it() {
    for (ohms, watts, over) in [(100.0, 0.25, 0), (99.0, 0.25, 1), (1e12, 0.0, 1)] {
        let load = ElementSpec {
            most_heat: Some(Heat { watts, ohms }),
            ..element(0, 1, Conductor::Resistor(ohms))
        };
        let load = two("load", Conductor::Resistor(ohms)).elements(vec![load]);
        let wires = [("power:5V", "load:a"), ("load:b", "power:GND")];
        let mut kernel = kernel(vec![power(), load], &wires);
        run(&mut kernel, us(100_000));
        assert_eq!(kernel.diagnostics().len(), over, "{ohms}");
    }
}

fn refused(parts: Vec<PartSpec>, wires: &[(&str, &str)]) -> LoadError {
    let netlist = Netlist {
        parts,
        wires: wires.iter().map(|&(a, b)| wire(a, b)).collect(),
        ..Netlist::default()
    };
    Kernel::new(netlist, &Options::default()).err().unwrap()
}

#[test]
fn elements_that_cannot_be() {
    let place = |part: &str, element| LoadError::Element {
        part: part.into(),
        element,
    };
    assert_eq!(refused(vec![ohms("r", -1.0)], &[]), place("r", 0));
    assert_eq!(refused(vec![ohms("r", f64::NAN)], &[]), place("r", 0));
    let twice = |second| {
        let first = element(0, 1, Conductor::Resistor(1.0));
        ohms("r", 1.0).elements(vec![first, second])
    };
    let beyond = element(0, 2, Conductor::Resistor(1.0));
    assert_eq!(refused(vec![twice(beyond)], &[]), place("r", 1));
    let ideal = |id| {
        let source = Conductor::Source {
            volts: 9.0,
            ohms: 0.0,
        };
        two(id, source)
    };
    let error = refused(
        vec![ideal("s1"), ideal("s2")],
        &[("s1:a", "s2:a"), ("s1:b", "s2:b")],
    );
    let (part, element) = ("s2".into(), 0);
    assert_eq!(error, LoadError::SourceLoop { part, element });
    let supply = [("power:5V", "r:a"), ("r:b", "count:VCC")];
    let error = refused(vec![power(), ohms("r", 1.0), counter("count")], &supply);
    assert_eq!(
        error,
        LoadError::SupplyNotFixed(PinRef::new("count", "VCC"))
    );
    // A second supply pin is none that the part measures from, and has no voltage of its own either.
    let pins = ["a", "b"].map(|name| pin(name, PinRole::Supply, None));
    let wires = [("power:5V", "r:a")];
    let part = PartSpec::metal("r", pins.into(), vec![]);
    let part = part.elements(vec![self::element(0, 1, Conductor::Resistor(1.0))]);
    let error = LoadError::SupplyNotFixed(PinRef::new("r", "b"));
    assert_eq!(refused(vec![power(), part], &wires), error);
    let look = ["a", "b"].map(|name| pin(name, PinRole::Observer, None));
    let look = PartSpec::metal("r", look.into(), vec![]);
    let looks = look.elements(vec![self::element(0, 1, LED)]);
    assert_eq!(refused(vec![looks], &[]), place("r", 0));
    let many: Vec<_> = (0..600).map(|n| two(&format!("d{n}"), LED)).collect();
    let chain: Vec<_> = (1..600)
        .map(|n| (format!("d{}:b", n - 1), format!("d{n}:a")))
        .collect();
    let chain: Vec<_> = chain.iter().map(|(a, b)| (&a[..], &b[..])).collect();
    assert!(matches!(
        refused(many, &chain),
        LoadError::TooMany { limit: 1_000, .. }
    ));
}

/// Chips that do what random numbers say, and a net of parts between their pins.
fn random_circuit(seed: u64) -> Netlist {
    let random = &mut Random(seed);
    let freq = |random: &mut Random| Freq::hz(1_000_000 + random.next() % 1_000_000).unwrap();
    let mut parts = vec![power()];
    let mut wires = Vec::new();
    let mut ends = vec!["power:GND".to_owned(), "power:5V".to_owned()];
    for id in ["x", "y", "z"] {
        parts.push(PartSpec::core(
            id,
            Box::new(Walker::new(random.next(), freq(random))),
        ));
        wires.extend(powered(id));
        ends.extend((0..4).map(|p| format!("{id}:p{p}")));
    }
    for n in 0..=random.below(12) {
        let id = format!("e{n}");
        parts.push(match random.below(3) {
            0 => two(&id, LED),
            _ => ohms(&id, [0.01, 220.0, 1e4, 1e6][random.below(4)]),
        });
        for pin in ["a", "b"] {
            wires.push(wire(
                &format!("{id}:{pin}"),
                &ends[random.below(ends.len())],
            ));
        }
        ends.push(format!("{id}:b"));
    }
    random.shuffle(&mut parts);
    random.shuffle(&mut wires);
    Netlist {
        parts,
        wires,
        ..Netlist::default()
    }
}

#[test]
fn slices_groups_and_the_order_in_the_file_change_no_bit() {
    let mut solved = 0;
    for seed in 0..60 {
        let mut seen: Option<(u64, Vec<u64>)> = None;
        for way in 0..4 {
            let mut netlist = random_circuit(seed);
            let random = &mut Random(way);
            if way > 0 {
                random.shuffle(&mut netlist.parts);
                random.shuffle(&mut netlist.wires);
            }
            let options = Options {
                trace: TraceMode::Hash,
                one_group: way % 2 == 1,
                ..Options::default()
            };
            let Ok(mut kernel) = Kernel::new(netlist, &options) else {
                break;
            };
            let end = us(3_000);
            let budget = if way > 1 {
                1 + random.next() % 5_000
            } else {
                u64::MAX
            };
            while kernel.run_until(end, Work::new(budget)) != RunStatus::Reached {}
            let ids: Vec<String> = (0..12).map(|n| format!("e{n}")).collect();
            let parts = ids.iter().filter_map(|id| kernel.part(id));
            let read = parts.filter_map(|p| kernel.element(p, 0));
            let read = read.flat_map(|e| [e.amps.to_bits(), e.amp_seconds.to_bits()]);
            let found = (kernel.trace_hash(), read.collect());
            solved += 1;
            assert_eq!(seen.get_or_insert(found.clone()), &found, "{seed} {way}");
        }
    }
    assert_eq!(solved, 240);
}

/// Every net joined to many others: the solver refuses the work and says so.
#[test]
fn without_an_answer_the_simulation_stops() {
    let random = &mut Random(1);
    let pins = (0..980).map(|n| pin(&format!("n{n}"), PinRole::Io, None));
    let mut join = || random.below(980) as u16;
    let web = (0..9_000).map(|_| element(join(), join(), Conductor::Resistor(100.0)));
    let web = PartSpec::metal("web", pins.collect(), vec![]).elements(web.collect());
    let wires = [
        ("r:a", "web:n0"),
        ("r:b", "power:5V"),
        ("web:n1", "power:GND"),
        ("alone:a", "power:5V"),
    ];
    let parts = vec![power(), web, ohms("r", 1.0), ohms("alone", 1.0)];
    let mut kernel = kernel(parts, &wires);
    let part = |id| kernel.part(id).unwrap();
    let (r, web, alone) = (part("r"), part("web"), part("alone"));
    let failed = RunStatus::Failed(SimTime::ZERO, Fault::SolverFailed(r));
    for _ in 0..2 {
        assert_eq!(kernel.run_until(us(1), Work::new(u64::MAX)), failed);
    }
    assert_eq!(kernel.around(web), [r, web]);
    assert_eq!(kernel.around(alone), [alone]);
    // Nothing is shown that is not an answer.
    assert_eq!(volts(&kernel, "web", "n0"), (0.0, Held::Not));
}
