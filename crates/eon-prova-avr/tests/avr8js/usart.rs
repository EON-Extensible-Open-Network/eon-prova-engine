// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/usart.spec.ts`.
//! A listener of `onByteTransmit`, `onConfigurationChange` or `onRxComplete` is here a signal in the list
//! of outputs; the line of `onLineTransmit` is what a host would make of the bytes sent.

use eon_prova_avr::{Avr, Signal, Usart, USART_0};

use crate::support::{bare, data, outputs, SREG};

const FREQ_16MHZ: u32 = 16_000_000;
const FREQ_11_0529MHZ: u32 = 11_059_200;

// USART0 Registers
const UCSR0A: u16 = 0xc0;
const UCSR0B: u16 = 0xc1;
const UCSR0C: u16 = 0xc2;
const UBRR0L: u16 = 0xc4;
const UBRR0H: u16 = 0xc5;
const UDR0: u16 = 0xc6;

// Register bit names
const U2X0: u8 = 2;
const TXEN: u8 = 8;
const RXEN: u8 = 16;
const UDRIE: u8 = 0x20;
const TXCIE: u8 = 0x40;
const RXC: u8 = 0x80;
const TXC: u8 = 0x40;
const UDRE: u8 = 0x20;
const USBS: u8 = 0x08;
const UPM0: u8 = 0x10;
const UPM1: u8 = 0x20;

// Interrupt address
const PC_INT_UDRE: u32 = 0x26;
const PC_INT_TXC: u32 = 0x28;
const UCSZ0: u8 = 2;
const UCSZ1: u8 = 4;
const UCSZ2: u8 = 4;

fn chip() -> Avr {
    let mut avr = bare();
    avr.add_usart(USART_0);
    avr
}

fn usart(avr: &Avr) -> &Usart {
    &avr.usarts[0]
}

/// `usart.baudRate`, at a clock of `hz`.
fn baud_rate(avr: &Avr, hz: u32) -> u32 {
    hz / usart(avr).bit_cycles(&avr.cpu)
}

/// Whether `onConfigurationChange` would have been called.
fn configured(avr: &mut Avr) -> bool {
    let config = |signal| matches!(signal, Signal::SerialConfig { .. });
    outputs(avr).into_iter().any(|output| config(output.signal))
}

fn sent(avr: &mut Avr) -> Vec<u8> {
    let byte = |signal| match signal {
        Signal::SerialSent { value, .. } => Some(value),
        _ => None,
    };
    outputs(avr)
        .into_iter()
        .filter_map(|output| byte(output.signal))
        .collect()
}

/// The lines that are complete: what is sent, up to each newline.
fn lines(avr: &mut Avr) -> Vec<String> {
    let bytes = sent(avr);
    let mut lines: Vec<String> = bytes
        .split(|&byte| byte == b'\n')
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect();
    lines.pop();
    lines
}

/// D9: a byte written while UDRE is clear is ignored, so this waits for UDRE after each one (avr8js writes
/// them all at once).
fn send(avr: &mut Avr, text: &str) {
    for byte in text.bytes() {
        avr.write_data(UDR0, byte);
        while data(avr, UCSR0A) & UDRE == 0 {
            avr.instruction();
            avr.tick();
        }
    }
}

/// should correctly calculate the baudRate from UBRR
#[test]
fn should_correctly_calculate_the_baud_rate_from_ubrr() {
    let mut avr = chip();
    avr.write_data(UBRR0H, 0);
    avr.write_data(UBRR0L, 5);
    assert_eq!(baud_rate(&avr, FREQ_11_0529MHZ), 115_200);
}

/// should correctly calculate the baudRate from UBRR in double-speed mode
#[test]
fn should_correctly_calculate_the_baud_rate_from_ubrr_in_double_speed_mode() {
    let mut avr = chip();
    avr.write_data(UBRR0H, 3);
    avr.write_data(UBRR0L, 64);
    avr.write_data(UCSR0A, U2X0);
    assert_eq!(baud_rate(&avr, FREQ_16MHZ), 2400);
}

/// should call onConfigurationChange when the baudRate changes
#[test]
fn should_call_on_configuration_change_when_the_baud_rate_changes() {
    let mut avr = chip();

    avr.write_data(UBRR0H, 0);
    assert!(configured(&mut avr));

    avr.write_data(UBRR0L, 5);
    assert!(configured(&mut avr));

    avr.write_data(UCSR0A, U2X0);
    assert!(configured(&mut avr));
}

/// should return 5-bits per byte when UCSZ = 0
#[test]
fn should_return_5_bits_per_byte_when_ucsz_0() {
    let mut avr = chip();
    avr.write_data(UCSR0C, 0);
    assert_eq!(usart(&avr).bits_per_char(&avr.cpu), 5);
}

/// should return 6-bits per byte when UCSZ = 1
#[test]
fn should_return_6_bits_per_byte_when_ucsz_1() {
    let mut avr = chip();
    avr.write_data(UCSR0C, UCSZ0);
    assert_eq!(usart(&avr).bits_per_char(&avr.cpu), 6);
}

/// should return 7-bits per byte when UCSZ = 2
#[test]
fn should_return_7_bits_per_byte_when_ucsz_2() {
    let mut avr = chip();
    avr.write_data(UCSR0C, UCSZ1);
    assert_eq!(usart(&avr).bits_per_char(&avr.cpu), 7);
}

/// should return 8-bits per byte when UCSZ = 3
#[test]
fn should_return_8_bits_per_byte_when_ucsz_3() {
    let mut avr = chip();
    avr.write_data(UCSR0C, UCSZ0 | UCSZ1);
    assert_eq!(usart(&avr).bits_per_char(&avr.cpu), 8);
}

/// should return 9-bits per byte when UCSZ = 7
#[test]
fn should_return_9_bits_per_byte_when_ucsz_7() {
    let mut avr = chip();
    avr.write_data(UCSR0C, UCSZ0 | UCSZ1);
    avr.write_data(UCSR0B, UCSZ2);
    assert_eq!(usart(&avr).bits_per_char(&avr.cpu), 9);
}

/// should call onConfigurationChange when bitsPerChar change
#[test]
fn should_call_on_configuration_change_when_bits_per_char_change() {
    let mut avr = chip();

    avr.write_data(UCSR0C, UCSZ0 | UCSZ1);
    assert!(configured(&mut avr));

    avr.write_data(UCSR0B, UCSZ2);
    assert!(configured(&mut avr));

    avr.write_data(UCSR0B, UCSZ2);
    assert!(!configured(&mut avr));
}

/// should return 1 when USBS = 0
#[test]
fn should_return_1_when_usbs_0() {
    let avr = chip();
    assert_eq!(usart(&avr).stop_bits(&avr.cpu), 1);
}

/// should return 2 when USBS = 1
#[test]
fn should_return_2_when_usbs_1() {
    let mut avr = chip();
    avr.write_data(UCSR0C, USBS);
    assert_eq!(usart(&avr).stop_bits(&avr.cpu), 2);
}

/// should return false when UPM1 = 0
#[test]
fn should_return_false_when_upm1_0() {
    let avr = chip();
    assert!(!usart(&avr).parity_enabled(&avr.cpu));
}

/// should return true when UPM1 = 1
#[test]
fn should_return_true_when_upm1_1() {
    let mut avr = chip();
    avr.write_data(UCSR0C, UPM1);
    assert!(usart(&avr).parity_enabled(&avr.cpu));
}

/// should return false when UPM0 = 0
#[test]
fn should_return_false_when_upm0_0() {
    let avr = chip();
    assert!(!usart(&avr).parity_odd(&avr.cpu));
}

/// should return true when UPM0 = 1
#[test]
fn should_return_true_when_upm0_1() {
    let mut avr = chip();
    avr.write_data(UCSR0C, UPM0);
    assert!(usart(&avr).parity_odd(&avr.cpu));
}

/// should invoke onByteTransmit when UDR0 is written to
#[test]
fn should_invoke_on_byte_transmit_when_udr0_is_written_to() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXEN);
    avr.write_data(UDR0, 0x61);
    assert_eq!(sent(&mut avr), [0x61]);
}

/// txEnable should equal true when the transitter is enabled
#[test]
fn tx_enable_should_equal_true_when_the_transitter_is_enabled() {
    let mut avr = chip();
    assert!(!usart(&avr).tx_enabled(&avr.cpu));
    avr.write_data(UCSR0B, TXEN);
    assert!(usart(&avr).tx_enabled(&avr.cpu));
}

/// rxEnable should equal true when the transitter is enabled
#[test]
fn rx_enable_should_equal_true_when_the_transitter_is_enabled() {
    let mut avr = chip();
    assert!(!usart(&avr).rx_enabled(&avr.cpu));
    avr.write_data(UCSR0B, RXEN);
    assert!(usart(&avr).rx_enabled(&avr.cpu));
}

/// should trigger data register empty interrupt if UDRE is set
#[test]
fn should_trigger_data_register_empty_interrupt_if_udre_is_set() {
    let mut avr = chip();
    avr.write_data(UCSR0B, UDRIE | TXEN);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_UDRE);
    assert_eq!(avr.cpu.cycles, 2);
    // D16: serving the interrupt does not clear UDRE (avr8js expects 0).
    assert_eq!(data(&avr, UCSR0A) & UDRE, UDRE);
}

/// should trigger data TX Complete interrupt if TXCIE is set
#[test]
fn should_trigger_data_tx_complete_interrupt_if_txcie_is_set() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXCIE | TXEN);
    avr.write_data(UDR0, 0x61);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.cpu.cycles = 1_000_000;
    avr.tick();
    assert_eq!(avr.cpu.pc, PC_INT_TXC);
    assert_eq!(avr.cpu.cycles, 1_000_000 + 2);
    assert_eq!(data(&avr, UCSR0A) & TXC, 0);
}

/// should not trigger data TX Complete interrupt if UDR was not written to
#[test]
fn should_not_trigger_data_tx_complete_interrupt_if_udr_was_not_written_to() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXCIE | TXEN);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    avr.tick();
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 0);
}

/// should not trigger any interrupt if interrupts are disabled
#[test]
fn should_not_trigger_any_interrupt_if_interrupts_are_disabled() {
    let mut avr = chip();
    avr.write_data(UCSR0B, UDRIE | TXEN);
    avr.write_data(UDR0, 0x61);
    avr.cpu.data[SREG] = 0; // SREG: 0 (disable interrupts)
    avr.cpu.cycles = 1_000_000;
    avr.tick();
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 1_000_000);
    assert_eq!(data(&avr, UCSR0A), TXC | UDRE);
}

/// should call onLineTransmit with the current line buffer after every newline
#[test]
fn should_call_on_line_transmit_with_the_current_line_buffer_after_every_newline() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXEN);
    send(&mut avr, "Hello\n");
    assert_eq!(lines(&mut avr), ["Hello"]);
}

/// should not call onLineTransmit if no newline was received
#[test]
fn should_not_call_on_line_transmit_if_no_newline_was_received() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXEN);
    send(&mut avr, "Hi");
    assert!(lines(&mut avr).is_empty());
}

/// should clear the line buffer after each call to onLineTransmit
#[test]
fn should_clear_the_line_buffer_after_each_call_to_on_line_transmit() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXEN);
    send(&mut avr, "Hi\nthere\n");
    assert_eq!(lines(&mut avr).last().map(String::as_str), Some("there"));
}

/// should return false if called when RX is busy
#[test]
fn should_return_false_if_called_when_rx_is_busy() {
    let mut avr = chip();
    avr.write_data(UCSR0B, RXEN);
    avr.write_data(UBRR0L, 103); // baud: 9600
    assert!(avr.receive(0, 10));
    assert!(!avr.receive(0, 10));
    avr.tick();
    assert!(!avr.receive(0, 10));
}

/// should set the TXC bit after ~1.04mS when baud rate set to 9600
#[test]
fn should_set_the_txc_bit_after_1_04ms_when_baud_rate_set_to_9600() {
    let mut avr = chip();
    avr.write_data(UCSR0B, TXEN);
    avr.write_data(UBRR0L, 103); // baud: 9600
    avr.write_data(UDR0, 0x48); // 'H'
    avr.cpu.cycles += 16000; // 1ms
    avr.tick();
    assert_eq!(data(&avr, UCSR0A) & TXC, 0);
    avr.cpu.cycles += 800; // 0.05ms
    avr.tick();
    assert_eq!(data(&avr, UCSR0A) & TXC, TXC);
}

/// should be ready to recieve the next byte after ~1.04ms when baudrate set to 9600
#[test]
fn should_be_ready_to_recieve_the_next_byte_after_1_04ms_when_baudrate_set_to_9600() {
    let mut avr = chip();
    let complete = Signal::SerialReceived {
        usart: 0,
        value: 0x42,
    };
    avr.write_data(UCSR0B, RXEN);
    avr.write_data(UBRR0L, 103); // baud: 9600
    assert!(avr.receive(0, 0x42));
    avr.cpu.cycles += 16000; // 1ms
    avr.tick();
    assert_eq!(data(&avr, UCSR0A) & RXC, 0); // byte not received yet
    assert!(usart(&avr).rx_busy());
    assert!(!outputs(&mut avr).iter().any(|o| o.signal == complete));
    avr.cpu.cycles += 800; // 0.05ms
    avr.tick();
    assert_eq!(data(&avr, UCSR0A) & RXC, RXC);
    assert!(!usart(&avr).rx_busy());
    assert!(outputs(&mut avr).iter().any(|o| o.signal == complete));
    assert_eq!(avr.read_data(UDR0), 0x42);
    assert_eq!(avr.read_data(UDR0), 0);
}
