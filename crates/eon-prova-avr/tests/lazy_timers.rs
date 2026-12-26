// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! A timer has an event only for a step that shows. This is the proof that no step is missed: the same
//! random programs on a second chip whose host reads every TCNT after every instruction, in a way that makes
//! all the steps since the last tick with their effects. So that chip never relies on the choice of the step.
//!
//! `EON_PROVA_LAZY=100000 cargo test --release -p eon-prova-avr --test lazy_timers` runs more programs.

#![allow(clippy::unwrap_used, reason = "a test, and its helpers")]

use std::fmt::Write;

use eon_prova_avr::{Avr, Event, Output, PinState, Signal, TimerConfig, TIMER_0, TIMER_2};
use eon_prova_avrasm::assemble;

const HZ: u32 = 16_000_000;
/// TCNT0, 1 and 2.
const TCNT: [u16; 3] = [0x46, 0x84, 0xb2];
/// TIFR0..2 and TIMSK0..2.
const FLAGS_AND_MASKS: [u16; 6] = [0x35, 0x36, 0x37, 0x6e, 0x6f, 0x70];
/// The registers of the timers but these, and the ports of their pins.
const REGISTERS: [u16; 26] = [
    0x44, 0x45, 0x46, 0x47, 0x48, 0x80, 0x81, 0x82, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b,
    0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0x24, 0x25, 0x2a, 0x2b, 0x61,
];

struct Random {
    seed: u32,
    /// Timer 1 always counts the edges on PD5, which is also OC0B. Otherwise it never does: which of the two
    /// timers comes first when one selects its clock while the other makes an edge is another question.
    external: bool,
}

impl Random {
    fn next(&mut self) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.seed >> 8
    }

    fn below(&mut self, limit: usize) -> usize {
        self.next() as usize % limit
    }

    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())]
    }

    fn register(&mut self) -> u16 {
        if self.below(3) == 0 {
            self.of(&FLAGS_AND_MASKS)
        } else {
            self.of(&REGISTERS)
        }
    }

    /// Values that make something happen in reasonable time.
    fn value(&mut self, register: u16) -> u8 {
        let any = self.next() as u8;
        match register {
            0x81 if self.external => any & 0x18 | 7,
            0x45 | 0x81 | 0xb1 => any & 0x18 | self.of(&[0, 1, 1, 1, 2, 2, 3, 4, 5]),
            0x46..=0x48 | 0x84 | 0x86 | 0x88 | 0x8a | 0xb2..=0xb4 => {
                let small = any & 15;
                self.of(&[0, 1, 0xff, small, small, any, any, any])
            }
            0x85 | 0x87 | 0x89 | 0x8b => self.of(&[any, any & 1, 0, 0]),
            _ => any,
        }
    }
}

/// Every interrupt returns at once.
fn program(random: &mut Random) -> Vec<u16> {
    let mut code = format!("jmp main\n{}main:\n", "reti\n".repeat(50));
    let interrupts = random.below(2) != 0;
    if interrupts {
        code.push_str("sei\n");
    }
    code.push_str("again:\n");
    for label in 0..20 + random.below(200) {
        let line = match random.below(16) {
            0..7 => {
                let register = random.register();
                let value = random.value(register);
                format!("ldi r17, {value}\n sts {register}, r17")
            }
            7 => format!("lds r18, {}\n sts 0x200, r18", random.register()),
            8 => format!(
                "sbis {}, {}\n inc r22",
                random.of(&[0x15, 0x16, 0x17]),
                random.below(3)
            ),
            9 | 10 => {
                let times = random.below(256);
                format!("ldi r19, {times}\n wait{label}: dec r19\n brne wait{label}")
            }
            // XCH and the stack store without telling the timers, the others with.
            11 => {
                let register = random.of(&FLAGS_AND_MASKS);
                let what = random.of(&["lac", "las", "lat", "xch"]);
                let bits = random.below(8);
                format!("ldi r30, {register}\n ldi r31, 0\n ldi r20, {bits}\n {what} Z, r20")
            }
            12 => {
                let register = random.of(&FLAGS_AND_MASKS);
                let bits = random.below(8);
                let end = if interrupts { "sei" } else { "nop" };
                format!(
                    "cli\n ldi r20, {bits}\n in r24, 0x3d\n in r25, 0x3e\n ldi r21, 0\n out 0x3e, r21
                    ldi r21, {register}\n out 0x3d, r21\n push r20\n out 0x3e, r25\n out 0x3d, r24\n {end}"
                )
            }
            13 if interrupts => random.of(&["sei", "sei", "cli"]).into(),
            _ => "nop".into(),
        };
        writeln!(code, "{line}").unwrap();
    }
    code.push_str("jmp again\n");
    assemble(&code).unwrap().words
}

fn chip(random: &mut Random) -> Avr {
    random.external = random.below(3) == 0;
    let mut avr = Avr::atmega328p(&program(random), HZ);
    for address in [0x24, 0x25, 0x2a, 0x2b] {
        avr.write_data(address, 0xff);
    }
    if random.external {
        avr.write_data(0x81, 7);
        avr.cpu.cycles += 1;
        avr.tick();
    }
    avr
}

/// What each pin did in each cycle, and the other signals.
fn in_order(outputs: &[Output]) -> (Vec<[u64; 4]>, Vec<Output>) {
    let mut changes = Vec::new();
    let mut others = Vec::new();
    for output in outputs {
        let Signal::Port {
            port, value, old, ..
        } = output.signal
        else {
            others.push(*output);
            continue;
        };
        for pin in (0..8).filter(|pin| (value ^ old) >> pin & 1 != 0) {
            changes.push([output.at, port.into(), pin, u64::from(value >> pin & 1)]);
        }
    }
    changes.sort_by_key(|&[at, port, pin, _]| (at, port, pin)); // keeps the order of equal ones
    (changes, others)
}

type State = (u32, u64, Vec<u8>, Vec<u16>, Vec<Option<PinState>>);

fn state(avr: &Avr) -> State {
    let data = avr.cpu.data[..=usize::from(avr.cpu.ram_end())].to_vec();
    let counters = avr.timers.iter().map(|t| t.counter(&avr.cpu)).collect();
    let pins = (0..24).map(|pin| avr.pin_state(pin / 8, pin % 8)).collect();
    (avr.cpu.pc, avr.cpu.cycles, data, counters, pins)
}

fn hear(avr: &mut Avr, said: &mut Vec<Output>) {
    said.extend(avr.cpu.outputs());
    avr.cpu.take_outputs(&mut Vec::new());
}

/// Makes every step at the latest after the instruction in which it is due. A timer that stands still, or
/// counts edges, has no steps to make; there reading takes over a TCNT that was written, and in avr8js that
/// makes a difference: otherwise the next edge does it, and is not counted.
///
/// A timer that knows that no step has shown only moves its counter. But if its TIFR is another one than it
/// thinks, it knows nothing. So a bit that no timer uses is another one meanwhile.
///
/// What reading leaves in the registers is taken back: the program can see it, in the high byte of TCNT1, which
/// is the one of the last time its low byte was read.
fn read_counters(avr: &mut Avr) {
    for ((counter, control), flags) in TCNT.into_iter().zip([0x45, 0x81, 0xb1]).zip(0x35..) {
        if (1..6).contains(&(avr.cpu.data[control] & 7)) {
            let registers = usize::from(counter)..=usize::from(counter) + 1;
            let before = avr.cpu.data[registers.clone()].to_vec();
            avr.cpu.data[flags] ^= 0x80;
            avr.read_data(counter);
            avr.cpu.data[flags] ^= 0x80;
            avr.cpu.data[registers].copy_from_slice(&before);
        }
    }
}

/// What a host can do between two runs.
fn interfere(random: &mut Random, lazy: &mut Avr, watched: &mut Avr) {
    let register = random.register();
    let value = random.value(register);
    let raw = random.of(&FLAGS_AND_MASKS);
    let what = random.below(8);
    let cycles = u64::from(random.next()) & 0xffff >> random.below(16);
    if what == 0 {
        *lazy = lazy.clone();
    }
    for avr in [lazy, watched] {
        match what {
            1 | 2 => avr.write_data(register, value),
            3 => avr.cpu.data[usize::from(raw)] = value & 7,
            4 => {
                avr.cpu.cycles += cycles;
                if value & 1 != 0 {
                    read_counters(avr);
                }
                avr.tick();
            }
            5 => avr.write_data(0x61, if value & 1 != 0 { 0x80 } else { value & 3 }),
            6 => avr.reset(),
            _ => {}
        }
    }
}

#[test]
fn no_step_that_shows_is_missed() {
    let mut random = Random {
        seed: 1,
        external: false,
    };
    let mut edges = 0;
    let programs = std::env::var("EON_PROVA_LAZY").map_or(300, |n| n.parse().unwrap());
    for number in 0..programs {
        let mut lazy = chip(&mut random);
        let mut watched = lazy.clone();
        let host = random.below(3) == 0;
        for piece in 0..30 {
            let [mut said, mut expected] = [Vec::new(), Vec::new()];
            if host {
                interfere(&mut random, &mut lazy, &mut watched);
            }
            let end = lazy.cpu.cycles + random.of(&[1, 3, 40, 700, 3000]);
            let by_hand = random.below(4) == 0;
            while lazy.cpu.cycles < end {
                if by_hand {
                    lazy.instruction();
                    lazy.tick();
                } else {
                    lazy.run(end);
                }
                hear(&mut lazy, &mut said);
            }
            while watched.cpu.cycles < end {
                watched.instruction();
                read_counters(&mut watched);
                watched.tick();
            }
            hear(&mut lazy, &mut said);
            hear(&mut watched, &mut expected);
            let place = format!("program {number}, piece {piece}, cycle {end}");
            assert_eq!(in_order(&said), in_order(&expected), "{place}");
            assert!(state(&lazy) == state(&watched), "{place}");
            edges += said.len();
        }
    }
    assert!(edges > 100 * programs, "{edges}");
}

/// Phase-correct PWM on all three timers, with a toggling pin.
fn phase_correct() -> Avr {
    let mut avr = Avr::atmega328p(&[0; 0x40], HZ);
    for (register, value) in [
        (0x24, 0xff),
        (0x2a, 0xff),
        (0x47, 200),
        (0x48, 77),
        (0x89, 1),
        (0x88, 0xff),
        (0x8a, 0x55),
        (0xb3, 99),
        (0xb4, 1),
        (0x44, 0x61),
        (0x80, 0xb3),
        (0xb0, 0x71),
        (0x45, 0x0a),
        (0x81, 0x11),
        (0xb1, 0x09),
    ] {
        avr.write_data(register, value);
    }
    avr.cpu.cycles = 1;
    avr.tick();
    avr
}

/// The work of a tick does not grow with the time that has passed.
#[test]
fn a_host_can_go_far_forward() {
    let period = 4 * 200 * 8 * 511 * 99; // of all three, with their toggling pins
    let [mut near, mut far] = [phase_correct(), phase_correct()];
    near.cpu.cycles += 12_345 + period;
    far.cpu.cycles += 12_345 + period * (u64::MAX / period - 2);
    for avr in [&mut near, &mut far] {
        avr.tick();
        avr.cpu.cycles += 7;
    }
    let seen = |avr| {
        let (_, _, data, counters, pins) = state(avr);
        (data, counters, pins)
    };
    assert_eq!(seen(&near), seen(&far));
}

#[test]
fn a_timer_reaches_the_last_cycle() {
    for control in [0x61, 0x62, 0x63, 0x60] {
        for clock in 1..6 {
            let mut avr = phase_correct();
            avr.cpu.cycles = u64::MAX - 900;
            avr.write_data(0x44, control);
            avr.write_data(0x45, clock);
            for ahead in [800, 90, 9, 1, 0] {
                avr.tick();
                avr.cpu.cycles = u64::MAX - ahead;
                avr.write_data(0x46, 254);
                avr.read_data(0x46);
                avr.timers[0].counter(&avr.cpu);
            }
            avr.tick();
            assert!(avr.cpu.events() <= 4);
        }
    }
}

fn run_program(avr: &mut Avr, program: &str, cycles: u64) {
    avr.cpu.write_flash(0, &assemble(program).unwrap().words);
    avr.run(cycles);
}

/// A timer knows that its flag is cleared when its interrupt comes, because the interrupt is enabled. The one
/// here comes although it is not any more: XCH has stored to TIMSK0 past the timer.
#[test]
fn a_flag_that_is_cleared_unexpectedly_is_set_again() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    let program = "
            jmp main
        _LOC 0x40       ; TIMER0 OVF
            inc r20
            reti
        _LOC 0x80
        main:
            ldi r16, 1
            sts 0x6e, r16   ; TOIE0
            out 0x25, r16   ; TCCR0B: a step in every cycle
        first:
            sbis 0x15, 0    ; TOV0
            rjmp first
            ldi r30, 0x6e
            ldi r31, 0
            xch Z, r1
            nop
            sei
            nop
            cli
            sbic 0x15, 0
            inc r21         ; the interrupt has cleared it
        second:
            sbis 0x15, 0
            rjmp second
            inc r22
        end:
            rjmp end
    ";
    run_program(&mut avr, program, 1000);
    assert_eq!(avr.cpu.data[0x6e], 0);
    assert_eq!(avr.cpu.data[20..23], [1, 0, 1]);
}

/// A host can write to the data past everything, in whatever way it goes on then.
#[test]
fn a_host_can_change_flags_in_the_data() {
    let by_run = |avr: &mut Avr, cycles| avr.run(cycles);
    let by_hand = |avr: &mut Avr, cycles| {
        while avr.cpu.cycles < cycles {
            avr.instruction();
            avr.tick();
        }
    };
    let by_reading = |avr: &mut Avr, cycles| {
        avr.cpu.cycles = cycles;
        avr.read_data(0x46);
    };
    let ways: [fn(&mut Avr, u64); 3] = [by_run, by_hand, by_reading];
    for (way, go_on) in ways.into_iter().enumerate() {
        // NOPs all through: the erased words behind a shorter program are no instructions, and telling
        // that would stop `run` for the output.
        let mut avr = Avr::atmega328p(&vec![0; 0x4000], HZ);
        avr.write_data(0x45, 1); // a step in every cycle, so an overflow every 256
        avr.run(400);
        assert_eq!(avr.cpu.data[0x35] & 1, 1);
        avr.cpu.data[0x35] = 0;
        go_on(&mut avr, 700);
        assert_eq!(avr.cpu.data[0x35] & 1, 1, "{way}");
        avr.tick();
        avr.cpu.data[0x6e] = 1; // TOIE0: only the next overflow asks for the interrupt
        avr.cpu.data[0x5f] = 0x80;
        go_on(&mut avr, 900);
        avr.tick();
        assert_eq!(avr.cpu.data[0x35] & 1, 0, "{way}");
        assert_eq!(avr.cpu.data[0x5f], 0, "{way}");
    }
}

/// As in chips that have one TIFR and one TIMSK for all their timers. Writing them is the business of the
/// timer that was added last; the other one has to notice.
#[test]
fn timers_can_share_their_flags() {
    let mut second = TimerConfig {
        tifr: TIMER_0.tifr,
        timsk: TIMER_0.timsk,
        overflow_flag: 0x40,
        overflow_enable: 0x40,
        ..TIMER_2
    };
    for (unit, bit) in second.compare.iter_mut().zip([0x80, 0x20]) {
        unit.flag = bit;
        unit.enable = bit;
    }
    let mut avr = Avr::new(&[0; 0x100], 0x800);
    avr.add_timer(TIMER_0);
    avr.add_timer(second);
    let program = "
            jmp main
        _LOC 0x40       ; TIMER0 OVF
            inc r22
            reti
        _LOC 0x80
        main:
            ldi r16, 1
            out 0x25, r16   ; TCCR0B: a step in every cycle
        first:
            sbis 0x15, 0    ; TOV0
            rjmp first
            inc r20
            out 0x15, r1    ; not written as one: lost, as in avr8js
        second:
            sbis 0x15, 0
            rjmp second
            inc r21
            sts 0x6e, r16   ; TOIE0
            sei
        end:
            rjmp end
    ";
    run_program(&mut avr, program, 256 * 4);
    assert_eq!(avr.cpu.data[20..23], [1, 1, 1]);
}

/// Three timers that toggle a pin every 100 cycles, all in the same cycle.
fn together(start_order: [usize; 3]) -> Avr {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    let timers: [&[(u16, u8)]; 3] = [
        &[(0x47, 99), (0x48, 99), (0x44, 0x52), (0x45, 1)],
        &[(0x88, 99), (0x80, 0x40), (0x81, 0x09)],
        &[(0xb3, 99), (0xb0, 0x42), (0xb1, 1)],
    ];
    for port in [0x24, 0x2a] {
        avr.write_data(port, 0xff);
    }
    avr.cpu.add_event(Event::Host(1), 100);
    for timer in start_order {
        for &(register, value) in timers[timer] {
            avr.write_data(register, value);
        }
    }
    avr.cpu.add_event(Event::Host(2), 100);
    avr.cpu.take_outputs(&mut Vec::new());
    avr
}

/// Whatever the host or the program has started first: the timers by their number, in a timer the units by
/// their letter, then the rest, the newest first.
#[test]
fn the_order_within_a_cycle_does_not_depend_on_history() {
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in orders {
        let mut avr = together(order);
        avr.run(100);
        let mut heard = Vec::new();
        avr.cpu.take_outputs(&mut heard);
        let signals: Vec<_> = heard
            .iter()
            .map(|output| (output.at, output.signal))
            .collect();
        let port = |port, value, old| Signal::Port {
            port,
            value,
            old,
            ddr: 0xff,
        };
        let expected = [
            port(2, 0x40, 0),
            port(2, 0x60, 0x40),
            port(0, 0x02, 0),
            port(0, 0x0a, 0x02),
            Signal::Host(2),
            Signal::Host(1),
        ];
        assert_eq!(signals, expected.map(|signal| (100, signal)), "{order:?}");
    }
}

/// A timer makes all its steps since the last tick in one go, in the cycle of the first of them. That counts
/// for the order, not the step that shows.
#[test]
fn the_first_step_since_the_last_tick_decides_the_order() {
    let mut avr = Avr::atmega328p(&[0; 0x40], HZ);
    for (register, value) in [
        (0x24, 0xff),
        (0x2a, 0xff),
        (0x47, 1),
        (0x44, 0x42),
        (0x45, 2), // timer 0: the first step in cycle 9, and that one shows
        (0xb3, 9),
        (0xb0, 0x42),
        (0xb1, 1), // timer 2: a step in every cycle, and that in cycle 10 shows
    ] {
        avr.write_data(register, value);
    }
    for cycles in [1, 7] {
        avr.cpu.cycles = cycles;
        avr.tick();
    }
    let mut heard = Vec::new();
    avr.cpu.take_outputs(&mut heard);
    avr.cpu.cycles = 12;
    avr.tick();
    avr.cpu.take_outputs(&mut heard);
    let ports = heard.iter().map(|output| match output.signal {
        Signal::Port { port, value, .. } => (port, value),
        _ => unreachable!(),
    });
    assert_eq!(ports.collect::<Vec<_>>(), [(0, 0x08), (2, 0x40)]);
}

/// Between a write to TCNT and the next tick, and for as long as the timer stands still.
#[test]
fn a_written_counter_is_read_back_at_once() {
    let mut avr = Avr::atmega328p(&[0; 0x40], HZ);
    avr.write_data(0x45, 1);
    avr.run(50);
    avr.write_data(0x46, 200);
    assert_eq!(avr.timers[0].counter(&avr.cpu), 200);
    assert_eq!(avr.read_data(0x46), 200);
    avr.write_data(0x45, 0);
    avr.run(100);
    avr.write_data(0x46, 77);
    assert_eq!(avr.read_data(0x46), 77);
}

/// Nothing happens before the cycle that is named, and a host that skips the time until then misses nothing.
#[test]
fn the_next_event_is_named() {
    let mut avr = Avr::atmega328p(&[0; 0x40], HZ);
    assert_eq!(avr.next_event_cycle(), None);
    avr.cpu.add_event(Event::Host(1), 5000);
    assert_eq!(avr.next_event_cycle(), Some(5000));
    avr.write_data(0x47, 99);
    avr.write_data(0x45, 2);
    assert_eq!(avr.next_event_cycle(), Some(1)); // the clock is selected
    avr.cpu.cycles = 1;
    avr.tick();
    assert_eq!(avr.next_event_cycle(), Some(1 + 8 * 99)); // OCF0A
    avr.cpu.data[0x35] = 7; // all flags are set, and no interrupt is enabled
    assert_eq!(avr.next_event_cycle(), Some(5000));
    avr.cpu.data[0x6e] = 1;
    assert_eq!(avr.next_event_cycle(), Some(1 + 8 * 256));
    avr.cpu.data[0x6e] = 0;
    avr.cpu.cycles = 3000;
    avr.tick();
    avr.cpu.data[0x35] = 0; // the overflow at 2049 is over
    assert_eq!(avr.next_event_cycle(), Some(1 + 8 * 512));
    avr.cpu.data[0x35] = 7;
    avr.cpu.clear_event(Event::Host(1));
    assert_eq!(avr.next_event_cycle(), None);

    let mut random = Random {
        seed: 7,
        external: false,
    };
    let [mut named, mut exact] = [0, 0];
    for number in 0..400 {
        let mut skips = Avr::atmega328p(&[0; 0x40], HZ);
        for address in [0x24, 0x25, 0x2a, 0x2b] {
            skips.write_data(address, 0xff);
        }
        for _ in 0..60 {
            let register = random.register();
            skips.write_data(register, random.value(register));
        }
        outside(&mut skips);
        let mut waits = skips.clone();
        for event in 0..12 {
            let start = waits.cpu.cycles;
            let due = skips.next_event_cycle();
            let end = due.unwrap_or(u64::MAX).min(start + 3000);
            let place =
                format!("chip {number}, event {event}, cycles {start} to {end}, due {due:?}");
            let before = outside(&mut waits);
            for cycle in start + 1..end {
                waits.cpu.cycles = cycle;
                read_counters(&mut waits);
                waits.tick();
                assert!(outside(&mut waits) == before, "{place}: {cycle}");
            }
            for cycle in [end - 1, end] {
                skips.cpu.cycles = cycle.max(start);
                skips.tick();
            }
            waits.cpu.cycles = end;
            read_counters(&mut waits);
            waits.tick();
            let after = outside(&mut waits);
            assert!(outside(&mut skips) == after, "{place}");
            assert!(state(&skips) == state(&waits), "{place}");
            named += usize::from(due == Some(end));
            exact += usize::from(due == Some(end) && before != after);
        }
    }
    // The others could have shown, but the pin was at that level already, or the like.
    assert!(named > 4000 && exact > 1000, "{named}, {exact}");
}

/// What the chip has said and stored.
fn outside(avr: &mut Avr) -> (Vec<Signal>, Vec<u8>) {
    let mut said = Vec::new();
    avr.cpu.take_outputs(&mut said);
    let signals = said.iter().map(|output| output.signal).collect();
    (signals, avr.cpu.data[..0x100].to_vec())
}
