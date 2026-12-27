// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Where the peripherals differ from the chip, found by reading them beside the data sheets. Every test
//! here fails: it asserts what the data sheet says. A fix takes the `#[ignore]` away.
//!
//! `DS` is the data sheet of the `ATmega328P` (Atmel 7810D, 01/15), `DS85` that of the `ATtiny25/45/85`
//! (Atmel 2586Q, 08/2013). Run it with `cargo test -p eon-prova-avr --test review -- --ignored`.

use eon_prova_avr::{
    Arrived, Avr, ClockConfig, CompareConfig, Output, PinState, PortConfig, Signal, TimerConfig,
    TwiAction, TIMER_0, TINY_TIMER_1,
};

const HZ: u32 = 16_000_000;
const SREG: usize = 0x5f;
const GLOBAL_INTERRUPTS: u8 = 0x80;

const EECR: u16 = 0x3f;
const EERIE: u8 = 0x08;
const EEMPE: u8 = 0x04;
const EEPE: u8 = 0x02;

const MCUSR: u16 = 0x54;
const WDTCSR: u16 = 0x60;
const CLKPR: u16 = 0x61;
const PRR: u16 = 0x64;

const ADCL: u16 = 0x78;
const ADCSRA: u16 = 0x7a;
const ADCSRB: u16 = 0x7b;
const ADMUX: u16 = 0x7c;

const UCSRA: u16 = 0xc0;
const UCSRB: u16 = 0xc1;
const UDR: u16 = 0xc6;
const RXC: u8 = 0x80;
const UDRE: u8 = 0x20;
const RXCIE: u8 = 0x80;
const UDRIE: u8 = 0x20;
const RXEN: u8 = 0x10;
const TXEN: u8 = 0x08;

const SPCR: u16 = 0x4c;
const SPSR: u16 = 0x4d;
const SPDR: u16 = 0x4e;

/// A chip whose program is nothing but NOP.
fn chip() -> Avr {
    Avr::atmega328p(&vec![0; 0x4000], HZ)
}

/// Runs for `cycles` and gives back everything the chip has said.
fn run(avr: &mut Avr, cycles: u64) -> Vec<Output> {
    let end = avr.cpu.cycles + cycles;
    let (mut all, mut some) = (Vec::new(), Vec::new());
    while avr.cpu.cycles < end {
        avr.run(end);
        avr.cpu.take_outputs(&mut some);
        all.append(&mut some);
    }
    all
}

fn data(avr: &Avr, address: u16) -> u8 {
    avr.cpu.data[usize::from(address)]
}

/// Whether an interrupt has been served since the I bit was set: no handler here ever returns.
fn interrupted(avr: &Avr) -> bool {
    avr.cpu.data[SREG] & GLOBAL_INTERRUPTS == 0
}

fn start_eeprom_write(avr: &mut Avr, other_bits: u8) {
    avr.write_data(EECR, other_bits | EEMPE);
    avr.write_data(EECR, other_bits | EEMPE | EEPE);
}

/// DS 7.6.3, EERIE: "The interrupt will not be generated during EEPROM write or SPM."
#[test]
#[ignore = "F1: known deviation, task L"]
fn the_eeprom_interrupt_waits_for_the_end_of_a_write() {
    let mut avr = chip();
    avr.write_data(EECR, EERIE);
    start_eeprom_write(&mut avr, EERIE);
    avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
    run(&mut avr, 100);
    assert_eq!(data(&avr, EECR) & EEPE, EEPE);
    assert!(!interrupted(&avr));
}

/// DS 7.6.3, EEPE: "When the write access time has elapsed, the EEPE bit is cleared by hardware." Software
/// cannot do it. `EECR |= (1 << EERIE)` during a write does it here, and the next byte is lost.
#[test]
#[ignore = "F2: known deviation, task L"]
fn a_write_to_eecr_does_not_end_the_eeprom_write() {
    let mut avr = chip();
    start_eeprom_write(&mut avr, 0);
    run(&mut avr, 100);
    let eecr = avr.read_data(EECR);
    avr.write_data(EECR, eecr | EERIE);
    assert_eq!(data(&avr, EECR) & EEPE, EEPE);
}

/// DS 7.6.3, EEPE: "Write a logical one to the EEMPE bit while writing a zero to EEPE in EECR" and only then
/// EEPE; EEMPE: "If EEMPE is zero, setting EEPE will have no effect."
#[test]
#[ignore = "F3: known deviation, task L"]
fn both_eeprom_write_bits_at_once_write_nothing() {
    let mut avr = chip();
    avr.write_data(0x40, 0x55); // EEDR
    avr.write_data(EECR, EEMPE | EEPE);
    assert_eq!(avr.eeprom.unwrap().memory[0], 0xff);
}

/// DS table 7-1: 3.4 ms for erase and write; table 7-2: 26,368 cycles of the calibrated RC oscillator, so it
/// is a time and does not follow the clock of the processor.
#[test]
#[ignore = "F4: known deviation, task L"]
fn an_eeprom_write_takes_as_long_at_8_mhz() {
    let mut avr = Avr::atmega328p(&vec![0; 0x4000], 8_000_000);
    start_eeprom_write(&mut avr, 0);
    run(&mut avr, 8 * 4000);
    assert_eq!(data(&avr, EECR) & EEPE, 0);
}

/// DS 23.9.2, ADSC: "ADSC will read as one as long as a conversion is in progress. [...] Writing zero to this
/// bit has no effect."
#[test]
fn a_conversion_cannot_be_taken_back() {
    let mut avr = chip();
    avr.write_data(ADCSRA, 0xc7);
    run(&mut avr, 100);
    avr.write_data(ADCSRA, 0x87);
    assert_eq!(data(&avr, ADCSRA) & 0x40, 0x40);
}

/// DS 23.9.2, ADEN: "Turning the ADC off while a conversion is in progress, will terminate this conversion."
#[test]
fn switching_the_adc_off_ends_the_conversion() {
    let mut avr = chip();
    avr.write_data(ADCSRA, 0xc7);
    run(&mut avr, 100);
    avr.write_data(ADCSRA, 0x07);
    run(&mut avr, 10_000);
    assert_eq!(data(&avr, ADCSRA) & 0x10, 0);
}

/// DS 23.9.3: "When ADCL is read, the ADC data register is not updated until ADCH is read."
#[test]
fn reading_adcl_holds_the_result_until_adch_is_read() {
    let mut avr = chip();
    avr.write_data(ADMUX, 0x40);
    for (volts, expected) in [(1.0, 204), (2.0, 204)] {
        avr.adc.as_mut().unwrap().channel_values[0] = volts;
        avr.write_data(ADCSRA, 0xc7);
        run(&mut avr, 5000);
        assert_eq!(avr.read_data(ADCL), expected);
    }
}

/// DS 23.9.3.1 (ADCL: R), 21.9.3 (TWSR bits 7 to 3: R), 7.6.1 (EEARH bits 7 to 2: R, 0): what is only for
/// reading does not change when it is written.
#[test]
#[ignore = "F8: known deviation, task L"]
fn read_only_bits_keep_their_values() {
    for (register, bits) in [(ADCL, 0xff), (0xb9, 0xf8), (0x42, 0xfc)] {
        let mut avr = chip();
        let before = data(&avr, register) & bits;
        avr.write_data(register, 0x54);
        assert_eq!(data(&avr, register) & bits, before, "{register:#x}");
    }
}

/// DS 9.11.3, PRTIM0: "Writing a logic one to this bit shuts down the Timer/Counter0 module." No bit of PRR
/// does anything here.
#[test]
#[ignore = "F9: known deviation, task L"]
fn the_power_reduction_register_stops_a_timer() {
    let mut avr = chip();
    avr.write_data(0x45, 1); // TCCR0B: the clock of the processor
    avr.write_data(PRR, 0x20);
    let before = avr.read_data(0x46);
    run(&mut avr, 100);
    avr.write_data(PRR, 0);
    assert!(avr.read_data(0x46).wrapping_sub(before) < 10);
}

/// DS 10.9.1, PORF: "This bit is set if a power-on reset occurs."
#[test]
#[ignore = "F10: known deviation, task L"]
fn a_new_chip_knows_that_the_power_came() {
    assert_eq!(chip().read_data(MCUSR), 1);
}

/// The chip after a reset by its watchdog.
fn after_a_watchdog_reset() -> Avr {
    let mut avr = chip();
    avr.write_data(WDTCSR, 0x18);
    avr.write_data(WDTCSR, 0x08); // WDE, 16 ms
    let said = run(&mut avr, 300_000);
    let resets = said.iter().filter(|o| o.signal == Signal::WatchdogReset);
    assert_eq!((resets.count(), data(&avr, MCUSR)), (1, 8));
    avr
}

/// DS 10.9.2, WDE: "WDE is always set when WDRF is set. [...] This feature ensures multiple resets during
/// conditions causing failure". So a program that does not switch it off is reset again after 16 ms.
#[test]
#[ignore = "F11: known deviation, task L"]
fn the_watchdog_goes_on_after_its_reset() {
    let mut avr = after_a_watchdog_reset();
    let said = run(&mut avr, 300_000);
    assert!(said.iter().any(|o| o.signal == Signal::WatchdogReset));
}

/// DS 10.9.2, WDE: "To clear WDE, WDRF must be cleared first."
#[test]
#[ignore = "F12: known deviation, task L"]
fn the_watchdog_stays_on_while_wdrf_is_set() {
    let mut avr = after_a_watchdog_reset();
    avr.write_data(WDTCSR, 0x18);
    avr.write_data(WDTCSR, 0);
    assert_eq!(data(&avr, WDTCSR) & 0x08, 0x08);
}

/// DS 10.9.2, WDCE: "To clear the WDE bit, and/or change the prescaler bits, WDCE must be set." To set WDE
/// it need not be.
#[test]
#[ignore = "F13: known deviation, task L"]
fn the_watchdog_can_be_switched_on_without_the_timed_sequence() {
    let mut avr = chip();
    avr.write_data(WDTCSR, 0x08);
    assert_eq!(data(&avr, WDTCSR) & 0x08, 0x08);
}

/// DS 10.9.2, WDIF: "When the I-bit in SREG and WDIE are set, the watchdog time-out interrupt is executed."
#[test]
#[ignore = "F14: known deviation, task L"]
fn a_watchdog_interrupt_that_is_disabled_does_not_come() {
    let mut avr = chip();
    avr.write_data(WDTCSR, 0x40);
    run(&mut avr, 300_000);
    assert_eq!(data(&avr, WDTCSR) & 0x80, 0x80);
    avr.write_data(WDTCSR, 0);
    avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
    run(&mut avr, 10);
    assert!(!interrupted(&avr));
}

/// DS 10.8.2: the watchdog counts an oscillator of its own, 128 kHz; table 10-2: 16 ms. That a slower clock
/// is chosen after it was started does not change the time.
#[test]
#[ignore = "F15: known deviation, task L"]
fn the_watchdog_does_not_follow_the_clock() {
    let mut avr = chip();
    avr.write_data(WDTCSR, 0x40);
    avr.write_data(CLKPR, 0x80);
    avr.write_data(CLKPR, 4); // a sixteenth: 1 MHz
    run(&mut avr, 20_000); // 20 ms
    assert_eq!(data(&avr, WDTCSR) & 0x80, 0x80);
}

/// DS 18.5.2, SPIF: "the SPIF bit is cleared by first reading the SPI status register with SPIF set, then
/// accessing the SPI data register (SPDR)."
#[test]
#[ignore = "F16: known deviation, task L"]
fn reading_the_spi_data_clears_its_flag() {
    let mut avr = chip();
    avr.write_data(SPCR, 0x50);
    avr.write_data(SPDR, 1);
    run(&mut avr, 100);
    assert_eq!(avr.read_data(SPSR) & 0x80, 0x80);
    avr.read_data(SPDR);
    assert_eq!(avr.read_data(SPSR) & 0x80, 0);
}

/// DS 18.5.1, MSTR: "If SS is configured as an input and is driven low while MSTR is set, MSTR will be
/// cleared, and SPIF in SPSR will become set."
#[test]
#[ignore = "F17: known deviation, task L"]
fn a_low_ss_input_ends_the_master_mode() {
    let mut avr = chip();
    avr.set_pin(0, 2, true);
    avr.write_data(SPCR, 0x50);
    avr.set_pin(0, 2, false);
    let master = data(&avr, SPCR) & 0x10;
    assert_eq!((master, data(&avr, SPSR) & 0x80), (0, 0x80));
}

fn arrive(avr: &mut Avr, value: u16) {
    let arrived = Arrived {
        value,
        ..Arrived::default()
    };
    avr.arrive(0, arrived);
}

/// DS 19.10.2, `RXCn`: set "when there are unread data in the receive buffer"; 19.10.3, `RXENn`: it is
/// "Disabling the receiver" that flushes the buffer. A write to UCSR0B with RXEN on, as by the
/// interrupt that sends the last byte of a text and then switches itself off, keeps what waits.
#[test]
fn writing_ucsrb_does_not_lose_a_received_byte() {
    let mut avr = chip();
    avr.write_data(UCSRB, RXCIE | RXEN | TXEN | UDRIE);
    arrive(&mut avr, 0x41);
    avr.write_data(UCSRB, RXCIE | RXEN | TXEN); // the last byte to send is in UDR
    assert_eq!(data(&avr, UCSRA) & RXC, RXC);
    avr.write_data(UCSRB, TXEN); // the receiver off: flushed
    assert_eq!(data(&avr, UCSRA) & RXC, 0);
}

/// DS 19.6.3: the routine "must either write new data to `UDRn` in order to clear `UDREn` or disable the data
/// register empty interrupt, otherwise a new interrupt will occur". So serving it does not clear UDRE.
/// A routine that only disables it hears of the empty buffer again when it enables it.
#[test]
fn serving_the_data_register_empty_interrupt_leaves_its_flag() {
    let mut avr = chip();
    avr.write_data(UCSRB, TXEN);
    avr.write_data(UCSRB, TXEN | UDRIE);
    avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
    run(&mut avr, 10);
    assert!(interrupted(&avr));
    assert_eq!(data(&avr, UCSRA) & UDRE, UDRE);
    avr.write_data(UCSRB, TXEN);
    avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
    run(&mut avr, 10);
    assert!(!interrupted(&avr));
    avr.write_data(UCSRB, TXEN | UDRIE);
    run(&mut avr, 10);
    assert!(interrupted(&avr));
}

/// DS 19.10.1: "The receive buffer consists of a two level FIFO."
#[test]
fn two_received_bytes_wait() {
    let mut avr = chip();
    avr.write_data(UCSRB, RXEN);
    arrive(&mut avr, 0x41);
    arrive(&mut avr, 0x42);
    assert_eq!([avr.read_data(UDR), avr.read_data(UDR)], [0x41, 0x42]);
}

/// DS 19.10.2: `RXCn` and `UDREn` are read only; a write to UCSR0A changes TXC, U2X and MPCM.
#[test]
fn writing_ucsra_keeps_the_receive_and_empty_flags() {
    let mut avr = chip();
    avr.write_data(UCSRB, RXEN);
    arrive(&mut avr, 0x41);
    avr.write_data(UCSRA, 0x02); // U2X
    assert_eq!(data(&avr, UCSRA), RXC | UDRE | 0x02);
    avr.write_data(UCSRA, 0x40); // clears TXC, sets nothing
    assert_eq!(data(&avr, UCSRA), RXC | UDRE);
}

/// DS 19.7.4, 19.10.2: with the buffer full and a third byte in the shift register, the next start bit loses
/// that third one. DOR tells it with the byte that follows; FE and UPE stay with their own bytes.
#[test]
fn a_fourth_byte_costs_the_third_and_says_so() {
    let mut avr = chip();
    avr.write_data(UCSRB, RXEN);
    let status = |avr: &Avr| data(avr, UCSRA) & (RXC | 0x10 | 0x08 | 0x04);
    for (value, framing_error) in [(1, false), (2, true), (3, false), (4, false)] {
        let parity_error = value == 4;
        avr.arrive(
            0,
            Arrived {
                value,
                framing_error,
                parity_error,
            },
        );
    }
    assert_eq!((status(&avr), avr.read_data(UDR)), (RXC, 1));
    assert_eq!((status(&avr), avr.read_data(UDR)), (RXC | 0x10, 2));
    assert_eq!((status(&avr), avr.read_data(UDR)), (RXC | 0x08 | 0x04, 4));
    assert_eq!(status(&avr), 0);
    arrive(&mut avr, 5);
    avr.write_data(UCSRB, 0);
    assert_eq!(status(&avr), 0);
}

fn sent(said: &[Output]) -> usize {
    let sent = |o: &&Output| matches!(o.signal, Signal::SerialSent { .. });
    said.iter().filter(sent).count()
}

/// DS 19.10.1: "Data written to `UDRn` when the `UDREn` flag is not set, will be ignored by the USART
/// transmitter." One byte is in the shift register and one in the buffer; the third is lost.
#[test]
fn a_byte_for_a_full_transmitter_is_ignored() {
    let mut avr = chip();
    avr.write_data(UCSRB, TXEN);
    for value in [1, 2, 3] {
        avr.write_data(UDR, value);
    }
    assert!(sent(&run(&mut avr, 1000)) < 3);
}

/// DS 19.10.1: only when "the transmitter is enabled" does it load the data and send them.
#[test]
fn a_disabled_transmitter_sends_nothing() {
    let mut avr = chip();
    avr.write_data(UDR, 0x41);
    assert_eq!(sent(&run(&mut avr, 1000)), 0);
}

/// DS 19.6: the second byte waits in UDR (UDRE clear), moves on as the first ends, without a pause, and
/// only then is UDRE set; TXC comes when both are out. Switching the transmitter off lets them finish.
#[test]
fn bytes_in_a_row_leave_without_a_gap() {
    let mut avr = chip();
    avr.write_data(UCSRB, TXEN);
    avr.write_data(UDR, 1);
    assert_eq!(data(&avr, UCSRA), UDRE);
    avr.write_data(UDR, 2);
    assert_eq!(data(&avr, UCSRA), 0);
    let mut copy = avr.clone();
    avr.write_data(UCSRB, 0);
    let char_cycles = avr.usarts[0].char_cycles(&avr.cpu);
    for chip in [&mut avr, &mut copy] {
        let start = chip.cpu.cycles;
        let said = run(chip, 3 * char_cycles);
        let bytes: Vec<(u64, u8)> = said
            .iter()
            .filter_map(|o| match o.signal {
                Signal::SerialSent { value, .. } => Some((o.at - start, value)),
                _ => None,
            })
            .collect();
        assert_eq!(bytes[1..], [(char_cycles, 2)]);
        assert_eq!(data(chip, UCSRA), UDRE | 0x40);
    }
}

#[test]
fn a_reset_drops_the_byte_that_waits() {
    let mut avr = chip();
    avr.write_data(UCSRB, TXEN);
    avr.write_data(UDR, 1);
    avr.write_data(UDR, 2);
    avr.reset();
    assert_eq!(data(&avr, UCSRA) & UDRE, UDRE);
    assert_eq!(sent(&run(&mut avr, 100_000)), 1);
}

/// Port B, both timers. Timer 0 gives PB1 as OC0B.
fn attiny85() -> Avr {
    let compare = |ocr, interrupt, bit, pin| CompareConfig {
        ocr,
        interrupt,
        flag: bit,
        enable: bit,
        port: 0x38,
        pin,
    };
    let mut avr = Avr::new(&vec![0; 0x1000], 512);
    avr.add_clock(ClockConfig { clkpr: 0x46 }, HZ);
    avr.add_port(PortConfig::new(0x36));
    avr.add_timer(TimerConfig {
        compare: [
            compare(0x49, 10, 16, 0),
            compare(0x48, 11, 8, 1),
            CompareConfig::default(),
        ],
        overflow_interrupt: 5,
        overflow_flag: 2,
        overflow_enable: 2,
        tifr: 0x58,
        timsk: 0x59,
        tcnt: 0x52,
        tccra: 0x4a,
        tccrb: 0x53,
        ..TIMER_0
    });
    avr.add_tiny_timer(TINY_TIMER_1);
    avr
}

/// DS85 table 10-4, PB1: PVOE is "OC0B Enable + OC1A Enable + `USI_THREE_WIRE`", PVOV "OC0B + OC1A + DO": with
/// both connected the pin is high while one of them is. Here the last one to change decides.
#[test]
#[ignore = "F23: known deviation, task L"]
fn pb1_of_an_attiny85_is_high_while_oc0b_or_oc1a_is() {
    let mut avr = attiny85();
    avr.write_data(0x37, 2); // DDRB
    avr.write_data(0x48, 0x80); // OCR0B
    avr.write_data(0x4a, 0x23); // TCCR0A: fast PWM, OC0B high until it matches
    avr.write_data(0x53, 3); // TCCR0B: clock / 64
    avr.write_data(0x4d, 0xff); // OCR1C
    avr.write_data(0x4e, 10); // OCR1A
    avr.write_data(0x50, 0x61); // TCCR1: PWM, OC1A high until it matches, clock / 1
    run(&mut avr, 256 * 64 + 100); // OC0B is high for the next 8000 cycles
    let mut low = 0;
    for _ in 0..500 {
        run(&mut avr, 10);
        low += usize::from(avr.pin_state(0, 1) != Some(PinState::High));
    }
    assert_eq!(low, 0);
}

const TIFR0: u16 = 0x35;
const TIFR1: u16 = 0x36;
const GTCCR: u16 = 0x43;
const TCCR0A: u16 = 0x44;
const TCCR0B: u16 = 0x45;
const TCNT0: u16 = 0x46;
const OCR0A: u16 = 0x47;
const OCR0B: u16 = 0x48;
const TCCR1A: u16 = 0x80;
const TCCR1B: u16 = 0x81;
const TCCR1C: u16 = 0x82;
const TCNT1: u16 = 0x84;
const ICR1: u16 = 0x86;
const OCR1A: u16 = 0x88;
const TCCR2A: u16 = 0xb0;
const TCCR2B: u16 = 0xb1;
const TCNT2: u16 = 0xb2;
const OCR2A: u16 = 0xb3;
const DDRD: u16 = 0x2a;
const PORTD: u16 = 0x2b;
const OCF_A: u8 = 2;
const OCF_B: u8 = 4;
const PORT_D: u8 = 2;

fn write_wide(avr: &mut Avr, address: u16, value: u16) {
    avr.write_data(address + 1, value.to_be_bytes()[0]);
    avr.write_data(address, value.to_le_bytes()[0]);
}

fn read_wide(avr: &mut Avr, address: u16) -> u16 {
    let low = avr.read_data(address);
    u16::from_le_bytes([low, avr.read_data(address + 1)])
}

/// For how many of the 256 steps of a period pin 6 of port D is high, with fast PWM on OC0A.
fn high_steps(ocr: u8) -> usize {
    let mut avr = chip();
    avr.write_data(DDRD, 0x40);
    avr.write_data(TCCR0A, 0x83); // fast PWM, clear on match, set at 0
    avr.write_data(TCCR0B, 2); // clock / 8
    avr.write_data(OCR0A, ocr);
    run(&mut avr, 2 * 256 * 8 + 4);
    let high = |avr: &Avr| avr.pin_state(PORT_D, 6) == Some(PinState::High);
    (0..256)
        .filter(|_| {
            run(&mut avr, 8);
            high(&avr)
        })
        .count()
}

/// DS 14.5: "if double buffering is disabled the CPU will access the `OCR0x` directly", so what is read is what
/// is compared. Here a value written while the timer still is in a PWM mode, where the Arduino core has put
/// it, is read back but never used: the timer goes on with the old one, 0, and gives no interrupt.
#[test]
fn a_compare_value_written_before_the_change_to_ctc_counts() {
    let mut avr = chip();
    avr.write_data(TCCR2A, 1); // phase correct PWM, clock / 64
    avr.write_data(TCCR2B, 4);
    run(&mut avr, 1000);
    avr.write_data(OCR2A, 249);
    avr.write_data(TCCR2A, 2); // CTC
    assert_eq!(avr.read_data(OCR2A), 249);
    let mut highest = 0;
    for _ in 0..600 {
        run(&mut avr, 64);
        highest = highest.max(avr.read_data(TCNT2));
    }
    assert_eq!(highest, 249);
}

/// DS 14.7.3: "If the OCR0A is set equal to BOTTOM, the output will be a narrow spike for each MAX+1 timer
/// clock cycle."
#[test]
#[ignore = "F25: known deviation, task L"]
fn fast_pwm_with_0_is_a_narrow_spike() {
    assert_eq!(high_steps(0), 1);
}

/// DS 14.7.3: "Setting the OCR0A equal to MAX will result in a constantly high or low output". With F25: it is
/// high for OCR + 1 steps, because the match takes effect with the next one (figure 14-10).
#[test]
#[ignore = "F26: known deviation, task L"]
fn fast_pwm_with_255_is_always_high() {
    assert_eq!(high_steps(255), 256);
}

/// DS 14.5: "A match will set the output compare flag at the next timer clock cycle"; figure 14-11: in CTC
/// mode this is when the counter goes from TOP to BOTTOM.
#[test]
#[ignore = "F27: known deviation, task L"]
fn the_compare_flag_comes_with_the_step_after_the_match() {
    let mut avr = chip();
    avr.write_data(TCCR0A, 2); // CTC
    avr.write_data(OCR0A, 9);
    avr.write_data(TCCR0B, 5); // clock / 1024
    while data(&avr, TIFR0) & OCF_A == 0 {
        run(&mut avr, 16);
    }
    assert_eq!(avr.read_data(TCNT0), 0);
}

/// DS 14.5: "The 8-bit comparator continuously compares TCNT0 with the output compare registers"; so it also
/// matches when the register is given the value the counter has.
#[test]
#[ignore = "F28: known deviation, task L"]
fn a_compare_value_equal_to_the_counter_matches() {
    let mut avr = chip();
    avr.write_data(TCCR0B, 5); // clock / 1024
    run(&mut avr, 10 * 1024 + 100);
    let now = avr.read_data(TCNT0);
    avr.write_data(OCR0B, now);
    run(&mut avr, 1024);
    assert_eq!(data(&avr, TIFR0) & OCF_B, OCF_B);
}

/// DS 14.7.2: "If the new value written to OCR0A is lower than the current value of TCNT0, the counter will
/// miss the compare match. The counter will then have to count to its maximum value (0xFF) and wrap around".
#[test]
#[ignore = "F29: known deviation, task L"]
fn a_counter_above_its_new_top_goes_on_to_255() {
    let mut avr = chip();
    avr.write_data(TCCR0A, 2); // CTC
    avr.write_data(OCR0A, 200);
    avr.write_data(TCCR0B, 3); // clock / 64
    run(&mut avr, 150 * 64 + 10);
    let before = avr.read_data(TCNT0);
    avr.write_data(OCR0A, 100);
    run(&mut avr, 10 * 64);
    assert_eq!(avr.read_data(TCNT0), before + 10);
}

/// DS 14.5: "Whenever TCNT0 equals OCR0A or OCR0B, the comparator signals a match". A counter that turns back
/// at 100 never equals 200.
#[test]
#[ignore = "F30: known deviation, task L"]
fn a_compare_value_above_the_top_never_matches() {
    let mut avr = chip();
    avr.write_data(TCCR0A, 2); // CTC
    avr.write_data(OCR0A, 100);
    avr.write_data(OCR0B, 200);
    avr.write_data(TCCR0B, 1);
    run(&mut avr, 1000);
    assert_eq!(data(&avr, TIFR0) & OCF_B, 0);
}

/// DS 14.7.2: "The waveform generated will have a maximum frequency of fOC0 = `fclk_I/O/2` when OCR0A is set to
/// zero (0x00)": the pin toggles with every step.
#[test]
#[ignore = "F31: known deviation, task L"]
fn ctc_with_0_toggles_the_pin_at_half_the_clock() {
    let mut avr = chip();
    avr.write_data(DDRD, 0x40);
    avr.write_data(TCCR0A, 0x42); // CTC, toggle OC0A
    avr.write_data(TCCR0B, 2); // clock / 8
    let changes = run(&mut avr, 100 * 8)
        .iter()
        .filter(|o| matches!(o.signal, Signal::Port { port: PORT_D, .. }))
        .count();
    assert!(changes > 95, "{changes} changes");
}

/// DS 16.1: "The prescaler is free running, i.e., operates independently of the clock select logic of the
/// Timer/Counter". Here every write to TCCR0B starts it again, so this timer never makes a step.
#[test]
#[ignore = "F32: known deviation, task L"]
fn writing_the_same_clock_again_does_not_hold_the_timer() {
    let mut avr = chip();
    for _ in 0..20 {
        avr.write_data(TCCR0B, 5); // clock / 1024
        run(&mut avr, 1000);
    }
    assert!((18..=20).contains(&avr.read_data(TCNT0)));
}

/// DS 16.4.1, TSM: "the value that is written to the PSRASY and PSRSYNC bits is kept, hence keeping the
/// corresponding prescaler reset signals asserted. This ensures that the corresponding Timer/Counters are
/// halted".
#[test]
#[ignore = "F33: known deviation, task L"]
fn gtccr_holds_the_timers() {
    let mut avr = chip();
    avr.write_data(GTCCR, 0x81); // TSM, PSRSYNC
    avr.write_data(TCCR0B, 2);
    run(&mut avr, 1000);
    assert_eq!(avr.read_data(TCNT0), 0);
}

/// DS 15.6: "The ICR1 register can only be written when using a waveform generation mode that utilizes the
/// ICR1 register for defining the counter's TOP value." Before that the value is lost on the chip.
#[test]
#[ignore = "F34: known deviation, task L"]
fn icr1_cannot_be_written_before_its_mode_is_set() {
    let mut avr = chip();
    write_wide(&mut avr, ICR1, 20_000);
    assert_eq!(read_wide(&mut avr, ICR1), 0);
}

/// DS 15.11.9, ICF1: "When the input capture register (ICR1) is set by the WGM13:0 to be used as the TOP
/// value, the ICF1 flag is set when the counter reaches the TOP value." No part of D4: nothing is captured.
#[test]
#[ignore = "F35: known deviation, task L"]
fn icf1_is_set_when_the_counter_reaches_icr1() {
    let mut avr = chip();
    avr.write_data(TCCR1A, 2); // fast PWM up to ICR1
    avr.write_data(TCCR1B, 0x19);
    write_wide(&mut avr, ICR1, 1000);
    run(&mut avr, 3000);
    assert_eq!(data(&avr, TIFR1) & 0x20, 0x20);
}

/// DS 14.6: with COM0A1:0 the pin shows "the internal `OC0x` register"; "If a system reset occur, the `OC0x`
/// register is reset to 0". Here the pin starts at the level of its PORT bit.
#[test]
#[ignore = "F36: known deviation, task L"]
fn a_pin_given_to_the_timer_shows_oc0a_and_not_port() {
    let mut avr = chip();
    avr.write_data(PORTD, 0x40);
    avr.write_data(DDRD, 0x40);
    avr.write_data(TCCR0A, 0x80); // clear OC0A on match; the timer stands still
    assert_eq!(avr.pin_state(PORT_D, 6), Some(PinState::Low));
}

/// DS 15.3: "Each 16-bit timer has a single 8-bit register for temporary storing of the high byte of the
/// 16-bit access. The same temporary register is shared between all 16-bit registers within each 16-bit
/// timer." An interrupt that writes OCR1A between the two reads of TCNT1 spoils the high byte.
#[test]
#[ignore = "F37: known deviation, task L"]
fn the_temporary_high_byte_is_shared_by_reads_and_writes() {
    let mut avr = chip();
    write_wide(&mut avr, TCNT1, 0x1234);
    run(&mut avr, 4);
    assert_eq!(avr.read_data(TCNT1), 0x34);
    avr.write_data(OCR1A + 1, 0x56);
    assert_eq!(avr.read_data(TCNT1 + 1), 0x56);
}

/// DS 15.11.3: "The FOC1A/FOC1B bits are always read as zero."
#[test]
#[ignore = "F38: known deviation, task L"]
fn foc1a_reads_as_zero() {
    let mut avr = chip();
    avr.write_data(TCCR1C, 0x80);
    assert_eq!(avr.read_data(TCCR1C), 0);
}

const EIFR: u16 = 0x3c;
const EIMSK: u16 = 0x3d;
const EICRA: u16 = 0x69;

/// DS 12.2.3: "When an edge or logic change on the INT0 pin triggers an interrupt request, INTF0 becomes set
/// (one). If the I-bit in SREG and the INT0 bit in EIMSK are set (one), the MCU will jump": the flag does not
/// wait for the enable bit. So a program can poll it, and an edge from before `attachInterrupt` counts.
#[test]
#[ignore = "F39: known deviation, task L"]
fn an_edge_sets_intf0_while_int0_is_off() {
    let mut avr = chip();
    avr.write_data(EICRA, 3); // rising edge
    avr.set_pin(PORT_D, 2, true);
    assert_eq!(data(&avr, EIFR) & 1, 1);
}

/// DS table 12-2: ISC01:0 = 2 asks for an interrupt at the falling edge only. Here the request of the low
/// level stays in the queue and is served for ever, even after the pin has gone high.
#[test]
#[ignore = "F40: known deviation, task L"]
fn a_low_level_asks_no_longer_once_an_edge_is_chosen() {
    let mut avr = chip();
    avr.write_data(EICRA, 0); // low level, and the pin is low
    avr.write_data(EIMSK, 1);
    avr.write_data(EICRA, 2); // falling edge
    avr.set_pin(PORT_D, 2, true);
    assert_eq!(data(&avr, EIFR) & 1, 0);
    let mut times = 0;
    for _ in 0..10 {
        avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
        run(&mut avr, 10);
        times += u8::from(interrupted(&avr));
    }
    assert!(times < 2, "served {times} times");
}

/// DS 12.2.3, INTF0: "This flag is always cleared when INT0 is configured as a level interrupt."
#[test]
#[ignore = "F41: known deviation, task L"]
fn intf0_reads_as_zero_for_a_low_level() {
    let mut avr = chip();
    avr.set_pin(PORT_D, 2, true);
    avr.write_data(EICRA, 0);
    avr.write_data(EIMSK, 1);
    avr.set_pin(PORT_D, 2, false);
    assert_eq!(data(&avr, EIFR) & 1, 0);
}

/// DS 13.2.4: "When reading back a software assigned pin value, a nop instruction must be inserted", figure
/// 13-4: an IN right after the OUT reads the level from before.
#[test]
#[ignore = "F42: known deviation, task L"]
fn pind_shows_a_new_level_one_cycle_late() {
    let program = [
        0xef0f, // ldi r16, 0xff
        0xb90a, // out DDRD, r16
        0xb90b, // out PORTD, r16
        0xb119, // in r17, PIND
        0xb129, // in r18, PIND
    ];
    let mut avr = Avr::atmega328p(&program, HZ);
    for _ in 0..program.len() {
        avr.instruction();
        avr.tick();
    }
    assert_eq!(avr.cpu.data[18], 0xff);
    assert_eq!(avr.cpu.data[17], 0);
}

/// DS 13.4.1, PUD: "When this bit is written to one, the pull-ups in the I/O ports are disabled even if the
/// `DDxn` and `PORTxn` registers are configured to enable the pull-ups".
#[test]
#[ignore = "F43: known deviation, task L"]
fn pud_switches_all_pull_ups_off() {
    let mut avr = chip();
    avr.write_data(PORTD, 0x04);
    avr.write_data(0x55, 0x10); // MCUCR
    assert_eq!(avr.pin_state(PORT_D, 2), Some(PinState::Input));
}

/// DS 23.9.5, DIDR0: "The corresponding PIN register bit will always read as zero when this bit is set."
#[test]
#[ignore = "F44: known deviation, task L"]
fn didr0_switches_a_digital_input_off() {
    let mut avr = chip();
    avr.set_pin(1, 0, true); // PC0
    avr.write_data(0x7e, 1);
    assert_eq!(avr.read_data(0x26) & 1, 0);
}

const TIFR_TINY: u16 = 0x58;
const TCCR1_TINY: u16 = 0x50;
const TCNT1_TINY: u16 = 0x4f;
const OCR1A_TINY: u16 = 0x4e;
const OCR1C_TINY: u16 = 0x4d;
const GTCCR_TINY: u16 = 0x4c;
const DDRB_TINY: u16 = 0x37;
const PORTB_TINY: u16 = 0x38;

/// DS85 12.2.2: "Timer/Counter1 acts as an up-counter, counting from $00 up to the value specified in the
/// output compare register OCR1C, and starting from $00 up again." Here it counts up and down, so a PWM signal
/// has half the frequency.
#[test]
#[ignore = "F45: known deviation, task L"]
fn timer_1_of_an_attiny85_only_counts_up_in_pwm_mode() {
    let mut avr = attiny85();
    avr.write_data(OCR1C_TINY, 99);
    avr.write_data(TCCR1_TINY, 0x64); // PWM on OC1A, clock / 8
    let mut backwards = 0;
    let mut before = 0;
    for _ in 0..1000 {
        run(&mut avr, 8);
        let now = avr.read_data(TCNT1_TINY);
        backwards += usize::from(now < before && now != 0);
        before = now;
    }
    assert_eq!(backwards, 0);
}

/// DS85 table 12-1: with `COM1A1:0` = 1 "`OC1x` cleared on compare match. Set when TCNT1 = $00", and its inverted
/// partner, which is on PB0 (table 10-4), the other way round. Here OC1A toggles at a match and PB0 is left out.
#[test]
#[ignore = "F46: known deviation, task L"]
fn oc1a_of_an_attiny85_has_an_inverted_partner_on_pb0() {
    let mut avr = attiny85();
    avr.write_data(DDRB_TINY, 3);
    avr.write_data(OCR1C_TINY, 99);
    avr.write_data(OCR1A_TINY, 49);
    avr.write_data(TCCR1_TINY, 0x54); // PWM on OC1A and its partner, clock / 8
    run(&mut avr, 10_000);
    let (mut high, mut partner) = (0, 0);
    for _ in 0..1000 {
        run(&mut avr, 8);
        high += u32::from(avr.pin_state(0, 1) == Some(PinState::High));
        partner += u32::from(avr.pin_state(0, 0) == Some(PinState::High));
    }
    assert!((450..=550).contains(&high), "high in {high} of 1000 steps");
    assert!((450..=550).contains(&partner), "partner: {partner}");
}

/// DS85 12.3.6: the initial value of OCR1C is 0xff. Here it is 0, so a timer in PWM mode stands still until it
/// is written.
#[test]
#[ignore = "F47: known deviation, task L"]
fn ocr1c_of_an_attiny85_starts_at_255() {
    let mut avr = attiny85();
    assert_eq!(avr.read_data(OCR1C_TINY), 0xff);
}

/// DS85 12.3.9, PLOCK: "When the PLOCK bit is set, the PLL is locked to the reference clock", within 100 us
/// after PLLE. A program that uses the fast clock of timer 1 waits for it, here for ever.
#[test]
#[ignore = "F48: known deviation, task L"]
fn the_pll_of_an_attiny85_locks() {
    let mut avr = attiny85();
    avr.write_data(0x47, 2); // PLLCSR: PLLE
    run(&mut avr, 16 * 150);
    assert_eq!(avr.read_data(0x47) & 1, 1);
}

/// DS85 12.3.2, FOC1A: it "forces a change in the compare match output pin PB1 (OC1A)". Here every write to
/// GTCCR or TCCR1 then gives OC1A and OC1B the levels of their PORT bits, so the strobe does nothing.
#[test]
#[ignore = "F49: known deviation, task L"]
fn foc1a_of_an_attiny85_moves_oc1a() {
    let mut avr = attiny85();
    avr.write_data(DDRB_TINY, 2);
    avr.write_data(PORTB_TINY, 0);
    avr.write_data(TCCR1_TINY, 0x30); // set OC1A on match; the timer stands still
    avr.write_data(GTCCR_TINY, 4); // FOC1A
    assert_eq!(avr.pin_state(0, 1), Some(PinState::High));
    avr.write_data(GTCCR_TINY, 0);
    assert_eq!(avr.pin_state(0, 1), Some(PinState::High));
}

/// DS85 12.2.2: "The value is latched into OCR1A or OCR1B when the Timer/Counter reaches OCR1C."
#[test]
#[ignore = "F50: known deviation, task L"]
fn ocr1a_of_an_attiny85_is_buffered_in_pwm_mode() {
    let mut avr = attiny85();
    avr.write_data(OCR1C_TINY, 200);
    avr.write_data(OCR1A_TINY, 100);
    avr.write_data(TCCR1_TINY, 0x64); // PWM on OC1A, clock / 8
    run(&mut avr, 5000);
    for place in [0, 10] {
        while avr.read_data(TCNT1_TINY) != place {
            run(&mut avr, 1);
        }
    }
    avr.write_data(TIFR_TINY, 0xff);
    avr.write_data(OCR1A_TINY, 20);
    run(&mut avr, 15 * 8); // now it is at 25
    assert_eq!(data(&avr, TIFR_TINY) & 0x40, 0);
}

const TWSR: u16 = 0xb9;
const TWDR: u16 = 0xbb;
const TWCR: u16 = 0xbc;
const TWINT: u8 = 0x80;
const TWSTA: u8 = 0x20;
const TWSTO: u8 = 0x10;
const TWWC: u8 = 0x08;
const TWEN: u8 = 0x04;
const TWIE: u8 = 0x01;

fn asks_for_start(outputs: &[Output]) -> bool {
    let start = |o: &Output| {
        matches!(
            o.signal,
            Signal::Twi {
                action: TwiAction::Start { .. },
                ..
            }
        )
    };
    outputs.iter().any(start)
}

/// DS 21.6: "Note that TWINT is NOT set after a STOP condition has been sent." Here it is, and with TWIE on
/// there is an interrupt with nothing to do.
#[test]
#[ignore = "F51: known deviation, task L"]
fn twint_is_not_set_after_a_stop() {
    let mut avr = chip();
    avr.write_data(TWCR, TWINT | TWSTA | TWEN);
    run(&mut avr, 10);
    avr.write_data(TWCR, TWINT | TWSTO | TWEN);
    run(&mut avr, 10);
    assert_eq!(avr.read_data(TWCR), TWEN);
}

/// DS 21.9.2, TWSTA: "if the bus is not free, the TWI waits until a STOP condition is detected, and then
/// generates a new START condition". Here a START that is asked for while the STOP is still on its way is
/// lost; the loop that waits for TWINT is left (F51), and then nothing answers any more.
#[test]
#[ignore = "F52: known deviation, task L"]
fn a_start_right_after_a_stop_waits_for_it() {
    let mut avr = chip();
    avr.twis[0].attached = true;
    avr.write_data(TWCR, TWINT | TWSTA | TWEN);
    assert!(asks_for_start(&run(&mut avr, 10)));
    avr.twis[0].complete_start(&mut avr.cpu);
    avr.write_data(TWCR, TWINT | TWSTO | TWEN);
    run(&mut avr, 10);
    avr.write_data(TWCR, TWINT | TWSTA | TWEN); // the STOP takes some microseconds
    let mut outputs = run(&mut avr, 10);
    avr.twis[0].complete_stop(&mut avr.cpu);
    outputs.append(&mut run(&mut avr, 10));
    assert!(asks_for_start(&outputs));
}

/// DS 21.9.2, TWINT: "Note that this flag is not automatically cleared by hardware when executing the
/// interrupt routine."
#[test]
#[ignore = "F53: known deviation, task L"]
fn serving_the_twi_interrupt_leaves_twint() {
    let mut avr = chip();
    avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
    avr.write_data(TWCR, TWINT | TWSTA | TWEN | TWIE);
    run(&mut avr, 10);
    assert!(interrupted(&avr));
    assert_eq!(avr.read_data(TWCR) & TWINT, TWINT);
}

/// DS 21.9.2, TWINT: it "must be cleared by software by writing a logic one to it", so a zero leaves it.
#[test]
#[ignore = "F54: known deviation, task L"]
fn twint_is_not_cleared_by_a_zero() {
    let mut avr = chip();
    avr.write_data(TWCR, TWINT | TWSTA | TWEN);
    run(&mut avr, 10);
    avr.write_data(TWCR, TWEN | TWIE);
    assert_eq!(avr.read_data(TWCR) & TWINT, TWINT);
}

/// DS table 21-3, STA and STO both 1: "STOP condition followed by a START condition will be transmitted and
/// TWSTO flag will be reset". The status is that of a first START, 0x08.
#[test]
#[ignore = "F55: known deviation, task L"]
fn stop_and_start_at_once_do_both() {
    let mut avr = chip();
    avr.write_data(TWCR, TWINT | TWSTA | TWEN);
    run(&mut avr, 10);
    avr.write_data(TWCR, TWINT | TWSTA | TWSTO | TWEN);
    run(&mut avr, 10);
    assert_eq!(avr.read_data(TWSR) & 0xf8, 0x08);
    assert_eq!(avr.read_data(TWCR) & TWSTO, 0);
}

/// DS 21.9.2, TWEN: "If this bit is written to zero, the TWI is switched off and all TWI transmissions are
/// terminated, regardless of any ongoing operation." This is how a program gets out of a bus that hangs.
#[test]
#[ignore = "F56: known deviation, task L"]
fn switching_the_twi_off_ends_what_it_does() {
    let mut avr = chip();
    avr.twis[0].attached = true;
    avr.write_data(TWCR, TWINT | TWSTA | TWEN);
    run(&mut avr, 10); // the answer never comes
    avr.write_data(TWCR, 0);
    avr.write_data(TWCR, TWINT | TWSTA | TWEN);
    assert!(asks_for_start(&run(&mut avr, 10)));
}

/// DS 21.9.2, TWWC: it "is set when attempting to write to the TWI data register TWDR when TWINT is low".
#[test]
#[ignore = "F57: known deviation, task L"]
fn writing_twdr_too_early_sets_twwc() {
    let mut avr = chip();
    avr.write_data(TWCR, TWEN);
    avr.write_data(TWDR, 0x55);
    assert_eq!(avr.read_data(TWCR) & TWWC, TWWC);
}

const USICR: u16 = 0x2d;
const USISR: u16 = 0x2e;
const USIDR: u16 = 0x2f;
const THREE_WIRE: u8 = 0x10;
const TWO_WIRE: u8 = 0x20;
const USISIF: u8 = 0x80;
const USIOIF: u8 = 0x40;
const USIDC: u8 = 0x10;

/// Its data pin is PB0, its clock pin PB2.
fn attiny85_with_usi() -> Avr {
    let mut avr = attiny85();
    avr.add_usi(0, 0, 2);
    avr
}

/// DS85 table 15-1, three-wire mode: "The Data Output (DO) pin overrides the corresponding bit in the PORTB
/// register", and DO is PB1 (table 10-4). Here the bit comes out of PB0, the data input.
#[test]
#[ignore = "F58: known deviation, task L"]
fn three_wire_mode_puts_its_data_on_pb1() {
    let mut avr = attiny85_with_usi();
    avr.write_data(DDRB_TINY, 2);
    avr.write_data(USICR, THREE_WIRE);
    avr.write_data(USIDR, 0x80);
    assert_eq!(avr.pin_state(0, 1), Some(PinState::High));
}

/// DS85 table 15-1, both USIWM bits 0: "Port pins operates as normal." In no mode does the unit write PORTB.
#[test]
#[ignore = "F59: known deviation, task L"]
fn usidr_does_not_change_portb() {
    let mut avr = attiny85_with_usi();
    avr.write_data(USIDR, 0x80);
    assert_eq!(avr.read_data(PORTB_TINY), 0);
}

/// DS85 15.3.4: a START is SDA going low while SCL is high. Here SCL going high while SDA is low is one too,
/// so every 0 that a master sends sets the flag.
#[test]
#[ignore = "F60: known deviation, task L"]
fn a_clock_edge_with_the_data_low_is_no_start() {
    let mut avr = attiny85_with_usi();
    avr.write_data(DDRB_TINY, 5);
    avr.write_data(USICR, TWO_WIRE);
    avr.write_data(PORTB_TINY, 4); // SCL goes high, SDA is low
    assert_eq!(avr.read_data(USISR) & USISIF, 0);
}

/// DS85 15.5.3, USISIF: "When two-wire mode is selected, the USISIF Flag is set (to one) when a start condition
/// has been detected." Here only the own output is looked at, so no slave can work. Goes with D3.
#[test]
#[ignore = "F61: known deviation, task L"]
fn the_usi_sees_a_start_from_outside() {
    let mut avr = attiny85_with_usi();
    avr.write_data(USICR, TWO_WIRE);
    avr.set_pin(0, 0, true);
    avr.set_pin(0, 2, true);
    avr.set_pin(0, 0, false);
    assert_eq!(avr.read_data(USISR) & USISIF, USISIF);
}

/// DS85 15.5.3, USIOIF: "The flag will only be cleared if a one is written to the USIOIF bit."
#[test]
#[ignore = "F62: known deviation, task L"]
fn serving_the_usi_overflow_interrupt_leaves_its_flag() {
    let mut avr = attiny85_with_usi();
    avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
    avr.write_data(USICR, TWO_WIRE | 0x40); // USIOIE
    avr.write_data(USISR, 15);
    avr.write_data(USICR, TWO_WIRE | 0x43); // one strobe
    run(&mut avr, 10);
    assert!(interrupted(&avr));
    assert_eq!(avr.read_data(USISR) & USIOIF, USIOIF);
}

/// DS85 15.5.3, USIDC: it "is logical one when bit 7 in the USI Data Register differs from the physical pin
/// value". Here bit 7 of PORTB is looked at, a pin that is not there.
#[test]
#[ignore = "F63: known deviation, task L"]
fn usidc_shows_that_somebody_holds_the_data_line() {
    let mut avr = attiny85_with_usi();
    avr.write_data(USICR, TWO_WIRE);
    avr.set_pin(0, 0, false);
    avr.write_data(USIDR, 0x80);
    assert_eq!(avr.read_data(USISR) & USIDC, USIDC);
}

/// DS 21.9.2, 21.9.4, 21.9.5 and 19.10.4, "Initial Value". TWINT is set here from the start, so a program that
/// waits for it before its first START does not see its mistake.
#[test]
#[ignore = "F64: known deviation, task L"]
fn registers_begin_with_their_initial_values() {
    let mut avr = chip();
    let registers = [TWCR, TWDR, 0xba, 0xc2]; // the last two are TWAR and UCSR0C
    let values = registers.map(|register| avr.read_data(register));
    assert_eq!(values, [0, 0xff, 0xfe, 0x06]);
}

/// DS 23.4, figures 23-4 to 23-7: a conversion holds its input 1.5 steps of the ADC clock after its start and
/// ends after 13; the first one after switching on after 13.5 and 25. In the free running mode the next one
/// starts where the last one ends, also when a long instruction hides that cycle.
#[test]
fn a_conversion_holds_its_input_and_ends_when_the_datasheet_says_so() {
    for (prescaler, steps) in [(1, 2_u64), (4, 16), (7, 128)] {
        let mut avr = chip();
        let start = avr.cpu.cycles;
        avr.write_data(ADCSRA, 0xe0 | prescaler); // ADEN, ADSC, ADATE
        let sample = |avr: &Avr| avr.adc.as_ref().unwrap().sample_at();
        let (mut begin, mut held, mut length) = (start, 27 * steps / 2, 25 * steps);
        for _ in 0..50 {
            assert_eq!(sample(&avr), Some(begin + held));
            begin += length;
            (held, length) = (3 * steps / 2, 13 * steps);
            while sample(&avr) != Some(begin + held) {
                assert!(
                    avr.cpu.cycles < begin + 8,
                    "{steps} steps: it did not start again"
                );
                avr.cpu.take_outputs(&mut Vec::new());
                avr.run(avr.cpu.cycles + 1);
            }
            assert!(avr.cpu.cycles >= begin, "{steps} steps: too early");
            assert_eq!(data(&avr, ADCSRA) & 0x50, 0x50); // ADSC stays, ADIF is set
        }
        avr.write_data(ADCSRA, 0x80 | prescaler); // no ADATE: the running one is the last
        run(&mut avr, 13 * steps + 8);
        assert_eq!((sample(&avr), data(&avr, ADCSRA) & 0x40), (None, 0));
    }
}

/// DS 23.9.4, ADTS: other events than the end of a conversion can start one. They do not here, and it is said.
#[test]
fn another_trigger_of_the_adc_is_told_and_starts_nothing() {
    for (first, second) in [((ADCSRB, 3), (ADCSRA, 0xa7)), ((ADCSRA, 0xa7), (ADCSRB, 3))] {
        let mut avr = chip();
        avr.write_data(first.0, first.1);
        assert_eq!(avr.cpu.outputs(), []);
        avr.write_data(second.0, second.1);
        let signals: Vec<_> = avr.cpu.outputs().iter().map(|o| o.signal).collect();
        assert_eq!(signals, [Signal::AdcTrigger(3)]);
        assert_eq!(avr.adc.as_ref().unwrap().sample_at(), None);
    }
}

/// DS 23.9.2, ADIF: "Alternatively, ADIF is cleared by writing a logical one to the flag."
#[test]
fn writing_a_one_to_adif_clears_it() {
    let mut avr = chip();
    avr.write_data(ADCSRA, 0xc7);
    run(&mut avr, 5000);
    assert_eq!(data(&avr, ADCSRA) & 0x10, 0x10);
    avr.write_data(ADCSRA, 0x87);
    assert_eq!(data(&avr, ADCSRA) & 0x10, 0x10);
    avr.write_data(ADCSRA, 0xd7);
    assert_eq!(data(&avr, ADCSRA) & 0x10, 0);
}

/// DS 23.9.2, ADIF: "Beware that if doing a read-modify-write on ADCSRA, a pending interrupt can be disabled."
#[test]
fn a_one_to_adif_takes_back_the_interrupt_that_waits() {
    for (value, comes) in [(0x9f, false), (0x8f, true)] {
        let mut avr = chip();
        avr.write_data(ADCSRA, 0xcf);
        run(&mut avr, 5000);
        avr.write_data(ADCSRA, value);
        avr.cpu.data[SREG] = GLOBAL_INTERRUPTS;
        run(&mut avr, 10);
        assert_eq!(interrupted(&avr), comes, "{value:#x}");
    }
}
