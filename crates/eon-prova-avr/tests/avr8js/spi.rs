// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/spi.spec.ts`.
//! Where the original's `onByte` answers with `completeTransfer` after the time of the transfer, the answer
//! is given with `answer` while the transfer runs.

use eon_prova_avr::{Avr, Signal, Spi, SPI};

use crate::support::{bare, data, outputs, program, run_to_break, SREG};

const FREQ_16MHZ: u32 = 16_000_000;

const R17: u16 = 17;

// SPI Registers
const SPCR: u16 = 0x4c;
const SPSR: u16 = 0x4d;
const SPDR: u16 = 0x4e;

// Register bit names
const SPR0: u8 = 1;
const SPR1: u8 = 2;
const CPOL: u8 = 4;
const CPHA: u8 = 8;
const MSTR: u8 = 0x10;
const DORD: u8 = 0x20;
const SPE: u8 = 0x40;
const SPIE: u8 = 0x80;
const WCOL: u8 = 0x40;
const SPIF: u8 = 0x80;
const SPI2X: u8 = 1;

fn chip() -> Avr {
    let mut avr = bare();
    avr.add_spi(SPI);
    avr
}

fn spi(avr: &Avr) -> &Spi {
    &avr.spis[0]
}

/// `spi.spiFrequency`.
fn frequency(avr: &Avr) -> u32 {
    FREQ_16MHZ / u32::from(spi(avr).clock_divider(&avr.cpu))
}

/// The bytes `onByte` would have got.
fn started(avr: &mut Avr) -> Vec<u8> {
    let byte = |signal| match signal {
        Signal::SpiStarted { value, .. } => Some(value),
        _ => None,
    };
    outputs(avr)
        .into_iter()
        .filter_map(|output| byte(output.signal))
        .collect()
}

/// should correctly calculate the frequency based on SPCR/SPST values
#[test]
fn should_correctly_calculate_the_frequency_based_on_spcr_spst_values() {
    let mut avr = chip();

    // Values in this test are based on Table 19-5 in the datasheet, page 177.

    // Standard SPI speed:
    avr.write_data(SPSR, 0);
    avr.write_data(SPCR, 0);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 4);
    avr.write_data(SPCR, SPR0);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 16);
    avr.write_data(SPCR, SPR1);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 64);
    avr.write_data(SPCR, SPR1 | SPR0);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 128);

    // Double SPI speed:
    avr.write_data(SPSR, SPI2X);
    avr.write_data(SPCR, 0);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 2);
    avr.write_data(SPCR, SPR0);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 8);
    avr.write_data(SPCR, SPR1);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 32);
    avr.write_data(SPCR, SPR1 | SPR0);
    assert_eq!(frequency(&avr), FREQ_16MHZ / 64);
}

/// should correctly report the data order (MSB/LSB first), based on SPCR value
#[test]
fn should_correctly_report_the_data_order_based_on_spcr_value() {
    let mut avr = chip();

    avr.write_data(SPCR, 0);
    assert!(!spi(&avr).lsb_first(&avr.cpu));

    avr.write_data(SPCR, DORD);
    assert!(spi(&avr).lsb_first(&avr.cpu));
}

/// should correctly report the SPI mode, based on SPCR value
#[test]
fn should_correctly_report_the_spi_mode_based_on_spcr_value() {
    let mut avr = chip();

    // Values in this test are based on Table 2 in the datasheet, page 174.
    avr.write_data(SPCR, 0);
    assert_eq!(spi(&avr).mode(&avr.cpu), 0);
    avr.write_data(SPCR, CPHA);
    assert_eq!(spi(&avr).mode(&avr.cpu), 1);
    avr.write_data(SPCR, CPOL);
    assert_eq!(spi(&avr).mode(&avr.cpu), 2);
    avr.write_data(SPCR, CPOL | CPHA);
    assert_eq!(spi(&avr).mode(&avr.cpu), 3);
}

/// should indicate slave/master operation, based on SPCR value
#[test]
fn should_indicate_slave_master_operation_based_on_spcr_value() {
    let mut avr = chip();

    assert!(!spi(&avr).is_master(&avr.cpu));

    avr.write_data(SPCR, MSTR);
    assert!(spi(&avr).is_master(&avr.cpu));
}

/// should call the `onByteTransfer` callback when initiating an SPI trasfer by writing to SPDR
#[test]
fn should_call_the_on_byte_transfer_callback_when_initiating_an_spi_trasfer_by_writing_to_spdr() {
    let mut avr = chip();

    avr.write_data(SPCR, SPE | MSTR);
    avr.write_data(SPDR, 0x8f);

    assert_eq!(started(&mut avr), [0x8f]);
}

/// should ignore SPDR writes when the SPE bit in SPCR is clear
#[test]
fn should_ignore_spdr_writes_when_the_spe_bit_in_spcr_is_clear() {
    let mut avr = chip();

    avr.write_data(SPCR, MSTR);
    avr.write_data(SPDR, 0x8f);

    assert!(started(&mut avr).is_empty());
}

/// should transmit a byte successfully (integration)
#[test]
fn should_transmit_a_byte_successfully() {
    // Based on code example from section 19.2 of the datasheet, page 172
    let source = format!(
        "
      ; register addresses
      _REPLACE SPCR, {}
      _REPLACE SPDR, {}
      _REPLACE SPSR, {}
      _REPLACE DDR_SPI, 0x4 ; PORTB

      SPI_MasterInit:
        ; Set MOSI and SCK output, all others input
        LDI r17, 0x28
        OUT DDR_SPI, r17

        ; Enable SPI, Master, set clock rate fck/16
        LDI r17, 0x51   ; (1<<SPE)|(1<<MSTR)|(1<<SPR0)
        OUT SPCR, r17

      SPI_MasterTransmit:
        LDI r16, 0xb8 ; byte to transmit
        OUT SPDR, r16

      Wait_Transmit:
        IN r16, SPSR
        SBRS r16, 7
        RJMP Wait_Transmit

      ; Now read the result into r17
        IN r17, SPDR
        BREAK
    ",
        SPCR - 0x20,
        SPDR - 0x20,
        SPSR - 0x20
    );
    let program = program(&source);
    let mut avr = Avr::new(&program.words, 8192);
    avr.add_spi(SPI);

    let mut received = None;
    run_to_break(&mut avr, |avr| {
        for byte in started(avr) {
            received = Some(byte);
            avr.spis[0].answer(&mut avr.cpu, 0x5b);
        }
    });

    // 16 cycles per clock * 8 bits = 128
    assert!(avr.cpu.cycles >= 128);

    assert_eq!(received, Some(0xb8));
    assert_eq!(data(&avr, R17), 0x5b);
}

/// should set the WCOL bit in SPSR if writing to SPDR while SPI is already transmitting
#[test]
fn should_set_the_wcol_bit_in_spsr_if_writing_to_spdr_while_spi_is_already_transmitting() {
    let mut avr = chip();

    avr.write_data(SPCR, SPE | MSTR);
    avr.write_data(SPDR, 0x50);
    avr.tick();
    assert_eq!(avr.read_data(SPSR) & WCOL, 0);

    avr.write_data(SPDR, 0x51);
    assert_eq!(avr.read_data(SPSR) & WCOL, WCOL);
}

/// should clear the SPIF bit and fire an interrupt when SPI transfer completes
#[test]
fn should_clear_the_spif_bit_and_fire_an_interrupt_when_spi_transfer_completes() {
    let mut avr = chip();

    avr.write_data(SPCR, SPE | SPIE | MSTR);
    avr.write_data(SPDR, 0x50);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------

    // At this point, write shouldn't be complete yet
    avr.cpu.cycles += 10;
    avr.tick();
    assert_eq!(avr.cpu.pc, 0);

    // 100 cycles later, it should (8 bits * 8 cycles per bit = 64).
    avr.cpu.cycles += 100;
    avr.tick();
    assert_eq!(data(&avr, SPSR) & SPIF, 0);
    assert_eq!(avr.cpu.pc, 0x22); // SPI Ready interrupt
}

/// should fire a pending SPI interrupt when SPIE flag is set
#[test]
fn should_fire_a_pending_spi_interrupt_when_spie_flag_is_set() {
    let mut avr = chip();

    avr.write_data(SPCR, SPE | MSTR);
    avr.write_data(SPDR, 0x50);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------

    // Wait for transfer to complete (8 bits * 8 cycles per bit = 64).
    avr.cpu.cycles += 64;
    avr.tick();

    assert_eq!(data(&avr, SPSR) & SPIF, SPIF);
    assert_eq!(avr.cpu.pc, 0); // Interrupt not taken (yet)

    // Enable the interrupt (SPIE)
    avr.write_data(SPCR, SPE | MSTR | SPIE);
    avr.tick();
    assert_eq!(avr.cpu.pc, 0x22); // SPI Ready interrupt
    assert_eq!(data(&avr, SPSR) & SPIF, 0);
}

/// should should only update SPDR when tranfer finishes (double buffering)
#[test]
fn should_should_only_update_spdr_when_tranfer_finishes_double_buffering() {
    let mut avr = chip();

    avr.write_data(SPCR, SPE | MSTR);
    avr.write_data(SPDR, 0x8f);
    avr.spis[0].answer(&mut avr.cpu, 0x88);

    avr.cpu.cycles = 10;
    avr.tick();
    assert_eq!(avr.read_data(SPDR), 0);

    avr.cpu.cycles = 32; // 4 cycles per bit * 8 bits = 32
    avr.tick();
    assert_eq!(avr.read_data(SPDR), 0x88);
}
