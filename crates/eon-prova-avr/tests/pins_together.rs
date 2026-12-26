// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Pins that change at one instant. A simulator of circuits knows them all at once and has to call
//! `Avr::set_pin` one after the other. The order of the calls must not be seen.

#[allow(dead_code, reason = "shared with the fuzz tests")]
#[path = "fuzz/program.rs"]
mod program;
#[allow(dead_code, reason = "shared with the fuzz tests")]
#[path = "fuzz/rng.rs"]
mod rng;

use eon_prova_avr::{Avr, PinState, Signal};
use rng::Random;

const HZ: u32 = 16_000_000;

/// Ports as they are counted in the chip.
const B: u8 = 0;
const D: u8 = 2;

const PCIFR: usize = 0x3b;
const EIFR: usize = 0x3c;

/// The whole state that a program or a host can see, now and after some more instructions.
#[derive(Debug, PartialEq)]
struct Seen {
    data: Vec<u8>,
    pins: Vec<PinState>,
    pc: u32,
    cycles: u64,
    next_event: Option<u64>,
    /// Of each port, what it has said last.
    ports: [Option<(u8, u8)>; 3],
}

fn seen(avr: &mut Avr) -> Seen {
    let mut outputs = Vec::new();
    avr.cpu.take_outputs(&mut outputs);
    let mut ports = [None; 3];
    for output in outputs {
        if let Signal::Port {
            port, value, ddr, ..
        } = output.signal
        {
            ports[usize::from(port)] = Some((value, ddr));
        }
    }
    let all = (0..3).flat_map(|port| (0..8).map(move |pin| (port, pin)));
    Seen {
        data: avr.cpu.data[..0x900].to_vec(),
        pins: all
            .filter_map(|(port, pin)| avr.pin_state(port, pin))
            .collect(),
        pc: avr.cpu.pc,
        cycles: avr.cpu.cycles,
        next_event: avr.next_event_cycle(),
        ports,
    }
}

/// Both chips get the same changes, the second one in another order.
fn compare(avr: &Avr, changes: &[(u8, u8, bool)], other: &[(u8, u8, bool)], what: &str) -> Avr {
    let mut chips = [avr.clone(), avr.clone()];
    for (chip, changes) in chips.iter_mut().zip([changes, other]) {
        for &(port, pin, high) in changes {
            chip.set_pin(port, pin, high);
        }
    }
    let [mut one, mut two] = chips;
    for step in 0..40 {
        assert_eq!(seen(&mut one), seen(&mut two), "{what}, step {step}");
        for chip in [&mut one, &mut two] {
            chip.instruction();
            chip.tick();
        }
    }
    one
}

#[test]
fn an_external_interrupt_and_a_pin_change() {
    // Interrupts on; vectors do nothing but return.
    let flash = [0x9518; 0x80];
    let mut avr = Avr::atmega328p(&flash, HZ);
    avr.write_data(0x69, 0x03); // EICRA: INT0 at a rising edge
    avr.write_data(0x3d, 0x01); // EIMSK
    avr.write_data(0x6d, 0x18); // PCMSK2: PD3 and PD4
    avr.write_data(0x6b, 0x03); // PCMSK0: PB0 and PB1
    avr.write_data(0x68, 0x05); // PCICR: ports B and D
    let [int0, pd3, pd4] = [2, 3, 4].map(|pin| (D, pin, true));
    let [pb0, pb1] = [0, 1].map(|pin| (B, pin, true));
    for (changes, eifr, pcifr) in [
        (vec![int0, pd4], 1, 4),
        (vec![pd3, pd4], 0, 4),
        (vec![int0, pd3, pb0, pb1], 1, 5),
    ] {
        let mut other = changes.clone();
        other.reverse();
        let mut chip = avr.clone();
        for &(port, pin, high) in &other {
            chip.set_pin(port, pin, high);
        }
        assert_eq!((chip.cpu.data[EIFR], chip.cpu.data[PCIFR]), (eifr, pcifr));
        compare(&avr, &changes, &other, "interrupts off");
        let mut on = avr.clone();
        on.cpu.data[0x5f] = 0x80;
        // Both interrupts are served, INT0 first.
        let after = compare(&on, &changes, &other, "interrupts on");
        assert_eq!((after.cpu.data[EIFR], after.cpu.data[PCIFR]), (0, 0));
    }
}

/// Registers of the ports, interrupts and timers.
const REGISTERS: [u16; 32] = [
    0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x3b, 0x3c, 0x3d, 0x68, 0x69, 0x6b, 0x6c,
    0x6d, 0x44, 0x45, 0x46, 0x47, 0x48, 0x6e, 0x80, 0x81, 0x84, 0x88, 0x6f, 0xb0, 0xb1, 0xb3, 0x70,
];

#[test]
fn random_pins_of_random_chips() {
    let mut noticed = 0;
    for seed in 0..3_000 {
        let mut random = Random(seed);
        let flash = program::set_up(&mut random, &REGISTERS, 60);
        let mut avr = Avr::atmega328p(&flash, HZ);
        for _ in 0..random.below(500) {
            avr.instruction();
            avr.tick();
        }
        avr.cpu.take_outputs(&mut Vec::new());
        let all = (0..3).flat_map(|port| (0..8).map(move |pin| (port, pin)));
        let mut changes: Vec<(u8, u8, bool)> = Vec::new();
        for (port, pin) in all {
            if random.one_in(3) {
                changes.push((port, pin, random.one_in(2)));
            }
        }
        let mut chip = avr.clone();
        for &(port, pin, high) in &changes {
            chip.set_pin(port, pin, high);
        }
        let flags = |avr: &Avr| (avr.cpu.data[EIFR], avr.cpu.data[PCIFR]);
        noticed += usize::from(changes.len() > 1 && flags(&chip) != flags(&avr));
        let mut other = changes.clone();
        for i in (1..other.len()).rev() {
            other.swap(i, random.below(i as u64 + 1) as usize);
        }
        compare(&avr, &changes, &other, &format!("seed {seed}"));
    }
    // In enough of them the changes ask for an interrupt.
    assert!(noticed > 300, "{noticed}");
}
