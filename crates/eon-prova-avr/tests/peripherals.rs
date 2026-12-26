// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a host does with the peripherals of a whole chip: hear what they say and answer in time.

use eon_prova_avr::{Arrived, Avr, Output, Signal, TwiAction};

const TWDR: u16 = 0xbb;
const TWCR: u16 = 0xbc;
const TWINT: u8 = 0x80;
const HZ: u32 = 16_000_000;

/// Runs to the next output and takes it, or gives up at `cycles`.
fn next(avr: &mut Avr, cycles: u64) -> Option<Output> {
    avr.run(cycles);
    let mut outputs = Vec::new();
    avr.cpu.take_outputs(&mut outputs);
    assert!(outputs.len() < 2, "{outputs:?}");
    outputs.pop()
}

#[test]
fn the_interrupt_after_an_answer_is_served_at_once() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    avr.twis[0].attached = true;
    avr.cpu.data[0x5f] = 0x80;
    avr.write_data(TWCR, 0xa5);
    let question = next(&mut avr, 100).unwrap();
    assert_eq!((question.at, avr.cpu.pc, avr.cpu.cycles), (1, 1, 1));
    avr.twis[0].complete_start(&mut avr.cpu);
    avr.run(3); // the two cycles of entering the interrupt, and no instruction
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0x30, 3));
}

#[test]
fn a_two_wire_bus_without_devices_acknowledges_nothing() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    avr.write_data(TWCR, 0xa4);
    assert!(next(&mut avr, 10).is_some());
    avr.write_data(TWDR, 0x44);
    avr.write_data(TWCR, 0x84);
    let action = TwiAction::Connect {
        address: 0x22,
        write: true,
    };
    let output = next(&mut avr, 20).unwrap();
    assert_eq!(output.signal, Signal::Twi { twi: 0, action });
    assert_eq!(avr.cpu.data[0xb9], 0x20);
    assert_eq!(avr.cpu.data[usize::from(TWCR)] & TWINT, TWINT);
}

#[test]
fn a_spi_transfer_brings_in_the_answer() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    avr.write_data(0x4c, 0x50); // SPCR: on, master, a quarter of the clock
    for (answers, expected) in [(&[][..], 0), (&[7][..], 7), (&[7, 9][..], 9)] {
        let start = avr.cpu.cycles;
        avr.write_data(0x4e, 0x11);
        let output = next(&mut avr, start + 10).unwrap();
        assert_eq!(
            output.signal,
            Signal::SpiStarted {
                spi: 0,
                value: 0x11
            }
        );
        for &answer in answers {
            avr.spis[0].answer(&mut avr.cpu, answer);
        }
        avr.run(start + 31);
        assert_eq!(avr.cpu.data[0x4d] & 0x80, 0);
        avr.run(start + 32);
        assert_eq!(avr.cpu.data[0x4d] & 0x80, 0x80);
        assert_eq!(avr.cpu.data[0x4e], expected);
    }
    // Too late: nothing is under way.
    avr.spis[0].answer(&mut avr.cpu, 1);
    avr.run(avr.cpu.cycles + 100);
    assert_eq!(avr.cpu.data[0x4e], 9);
}

#[test]
fn a_conversion_takes_the_channel_value_or_the_answer() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    avr.adc.as_mut().unwrap().channel_values[3] = 2.5;
    avr.write_data(0x7c, 0x43); // ADMUX: AVCC, channel 3
    for (answer, expected) in [(None, 512), (Some(100), 100), (Some(5000), 1023)] {
        avr.write_data(0x7a, 0xc0); // ADCSRA: on, start, half the clock
        let limit = avr.cpu.cycles + 10;
        assert!(next(&mut avr, limit).is_some());
        let adc = avr.adc.as_mut().unwrap();
        if let Some(answer) = answer {
            adc.answer(&mut avr.cpu, answer);
        }
        avr.run(avr.cpu.cycles + 60);
        let result = u16::from_le_bytes([avr.cpu.data[0x78], avr.cpu.data[0x79]]);
        assert_eq!(result, expected);
    }
}

#[test]
fn a_watchdog_reset_does_not_lose_what_is_under_way() {
    let mut avr = Avr::atmega328p(&[0xcfff], HZ); // rjmp to itself
    avr.write_data(0x60, 0x18); // WDTCSR: allow a change,
    avr.write_data(0x60, 0x08); // then reset after 16 ms, which are 256 000 cycles
    avr.write_data(0xc1, 0x08); // UCSR0B: transmitter on
    avr.write_data(0xc5, 0x08); // UBRR0H: 2049 * 16 * 10 cycles per byte
    let mut outputs = Vec::new();
    avr.cpu.take_outputs(&mut outputs);
    avr.run(100);
    avr.write_data(0xc6, 0x55);
    assert!(next(&mut avr, 1000).is_some());
    let reset = next(&mut avr, 300_000).unwrap();
    assert_eq!((reset.at, reset.signal), (256_000, Signal::WatchdogReset));
    assert_eq!((avr.cpu.pc, avr.cpu.sp()), (0, 0x8ff));
    assert_eq!(avr.cpu.data[0x54], 0x08); // MCUSR: it was the watchdog
    avr.run(327_938);
    assert_eq!(avr.cpu.data[0xc0] & 0x40, 0);
    avr.run(327_940);
    assert_eq!(avr.cpu.data[0xc0] & 0x40, 0x40);
}

#[test]
fn wdr_starts_the_watchdog_again() {
    let mut avr = Avr::atmega328p(&[0xcfff], HZ); // rjmp to itself
    avr.write_data(0x60, 0x18);
    avr.write_data(0x60, 0x08);
    avr.run(200_000);
    avr.cpu.write_flash(0, &[0x95a8]); // wdr
    avr.instruction();
    avr.cpu.write_flash(0, &[0xcfff]);
    avr.cpu.pc = 0;
    let reset = next(&mut avr, 1_000_000).unwrap();
    assert_eq!(reset.signal, Signal::WatchdogReset);
    // It looks at the old time, sees the new one and comes back then.
    assert!((456_000..456_003).contains(&reset.at), "{}", reset.at);
}

#[test]
fn a_byte_that_the_host_has_listened_to_arrives_as_one_that_the_chip_waits_for() {
    // sei; then rjmp to itself. The interrupt of the receiver is on.
    let chip = || {
        let mut avr = Avr::atmega328p(&[0x9478, 0xcfff], HZ);
        avr.write_data(0xc1, 0x90);
        avr.run(100);
        avr.cpu.take_outputs(&mut Vec::new());
        avr
    };
    let (mut waits, mut told) = (chip(), chip());
    assert_eq!(waits.cpu.cycles, told.cpu.cycles);
    let due = waits.cpu.cycles + 160;
    assert!(waits.receive(0, 0xa5));
    // The instruction that is under way when the byte is complete is finished first.
    waits.run(due);
    told.run(due);
    let arrived = Arrived {
        value: 0xa5,
        ..Arrived::default()
    };
    told.arrive(0, arrived);
    let heard = Signal::SerialReceived {
        usart: 0,
        value: 0xa5,
    };
    for avr in [&mut waits, &mut told] {
        assert_eq!(next(avr, 0).map(|o| o.signal), Some(heard));
        assert_eq!(avr.cpu.pc, 0x24);
        assert_eq!(avr.cpu.data[0xc0], 0xa0); // RXC, UDRE
    }
    assert_eq!(waits.cpu.cycles, told.cpu.cycles);
    assert_eq!(waits.cpu.data, told.cpu.data);
}

#[test]
fn a_wrong_byte_is_marked_until_it_is_read() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    avr.write_data(0xc1, 0x14); // receiver on, nine bits
    let arrived = Arrived {
        value: 0x1a5,
        framing_error: true,
        parity_error: true,
    };
    avr.arrive(0, arrived);
    assert_eq!(avr.cpu.data[0xc0], 0xb4); // RXC, UDRE, FE, UPE
    assert_eq!(avr.cpu.data[0xc1], 0x16); // the ninth bit
    assert_eq!(avr.read_data(0xc6), 0xa5);
    assert_eq!(avr.cpu.data[0xc0], 0x20);
    avr.write_data(0xc1, 0x04);
    avr.arrive(0, arrived);
    assert_eq!(avr.cpu.data[0xc0], 0x20); // the receiver is off
}
