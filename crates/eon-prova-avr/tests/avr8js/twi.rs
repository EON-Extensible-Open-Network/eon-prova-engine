// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `peripherals/twi.spec.ts`.
//! A mocked event handler is here `attached`: the test sees what the master does and answers it. Where the
//! original only spies on the handler it has from the start, nobody is attached.

use eon_prova_avr::{Avr, Cpu, Signal, Twi, TwiAction, TWI};

use crate::support::{bare, data, outputs, program, run_instructions, SREG};

const FREQ_16MHZ: u32 = 16_000_000;

// CPU registers
const R17: u16 = 17;

// TWI Registers
const TWBR: u16 = 0xb8;
const TWSR: u16 = 0xb9;
const TWDR: u16 = 0xbb;
const TWCR: u16 = 0xbc;

// Register bit names
const TWIE: u8 = 1;
const TWEN: u8 = 4;
const TWSTO: u8 = 0x10;
const TWSTA: u8 = 0x20;
const TWEA: u8 = 0x40;
const TWINT: u8 = 0x80;

fn chip() -> Avr {
    let mut avr = bare();
    avr.add_twi(TWI);
    avr
}

/// `twi.sclFrequency`.
fn scl_frequency(avr: &Avr) -> u32 {
    FREQ_16MHZ / avr.twis[0].clock_divider(&avr.cpu)
}

/// What the event handler would have been asked to do.
fn actions(avr: &mut Avr) -> Vec<TwiAction> {
    let action = |signal| match signal {
        Signal::Twi { action, .. } => Some(action),
        _ => None,
    };
    outputs(avr)
        .into_iter()
        .filter_map(|output| action(output.signal))
        .collect()
}

/// `twi.complete...()`.
fn complete(avr: &mut Avr, answer: impl FnOnce(&mut Twi, &mut Cpu)) {
    answer(&mut avr.twis[0], &mut avr.cpu);
}

/// `cpu.writeData(TWCR, value); cpu.cycles++; cpu.tick()`.
fn control(avr: &mut Avr, value: u8) {
    avr.write_data(TWCR, value);
    avr.cpu.cycles += 1;
    avr.tick();
}

/// A chip running a program of the TWI tests, with somebody attached. `source` may use the names of the
/// registers and of their bits.
fn master(source: &str) -> Avr {
    let source = format!(
        "
        ; register addresses
        _REPLACE TWSR, {TWSR}
        _REPLACE TWDR, {TWDR}
        _REPLACE TWCR, {TWCR}

        ; TWCR bits
        _REPLACE TWEN, {TWEN}
        _REPLACE TWSTO, {TWSTO}
        _REPLACE TWSTA, {TWSTA}
        _REPLACE TWEA, {TWEA}
        _REPLACE TWINT, {TWINT}
{source}"
    );
    let program = program(&source);
    let mut avr = Avr::new(&program.words, 8192);
    avr.add_twi(TWI);
    avr.twis[0].attached = true;
    avr
}

/// should correctly calculate the sclFrequency from TWBR
#[test]
fn should_correctly_calculate_the_scl_frequency_from_twbr() {
    let mut avr = chip();
    avr.write_data(TWBR, 0x48);
    avr.write_data(TWSR, 0); // prescaler: 1
    assert_eq!(scl_frequency(&avr), 100_000);
}

/// should take the prescaler into consideration when calculating sclFrequency
#[test]
fn should_take_the_prescaler_into_consideration_when_calculating_scl_frequency() {
    let mut avr = chip();
    avr.write_data(TWBR, 0x03);
    avr.write_data(TWSR, 0x01); // prescaler: 4
    assert_eq!(scl_frequency(&avr), 400_000);
}

/// should trigger data an interrupt if TWINT is set
#[test]
fn should_trigger_data_an_interrupt_if_twint_is_set() {
    let mut avr = chip();
    avr.write_data(TWCR, TWIE);
    avr.cpu.data[SREG] = 0x80; // SREG: I-------
    complete(&mut avr, Twi::complete_start); // This will set the TWINT flag
    avr.tick();
    assert_eq!(avr.cpu.pc, 0x30); // 2-wire Serial Interface Vector
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(data(&avr, TWCR) & TWINT, 0);
}

/// should call the startEvent handler when TWSTA bit is written 1
#[test]
fn should_call_the_start_event_handler_when_twsta_bit_is_written_1() {
    let mut avr = chip();
    control(&mut avr, TWINT | TWSTA | TWEN);
    assert_eq!(actions(&mut avr), [TwiAction::Start { repeated: false }]);
}

/// should connect successfully in case of repeated start (issue #91)
#[test]
fn should_connect_successfully_in_case_of_repeated_start() {
    let mut avr = chip();

    // Start condition
    control(&mut avr, TWINT | TWSTA | TWEN);
    actions(&mut avr);

    // Repeated start
    control(&mut avr, TWINT | TWSTA | TWEN);
    assert_eq!(actions(&mut avr), [TwiAction::Start { repeated: true }]);

    // Now try to connect...
    avr.write_data(TWDR, 0x80); // Address 0x40, write mode
    control(&mut avr, TWINT | TWEN);
    let connect = TwiAction::Connect {
        address: 0x40,
        write: true,
    };
    assert_eq!(actions(&mut avr), [connect]);
}

/// The program of the test that sends a byte to a slave.
const TRANSMIT: &str = "
        ; TWSR states
        _REPLACE START, 0x8         ; TWI start
        _REPLACE MT_SLA_ACK, 0x18   ; Slave Adresss ACK has been received
        _REPLACE MT_DATA_ACK, 0x28  ; Data ACK has been received

        ; Send start condition
        ldi r16, TWEN
        sbr r16, TWSTA
        sbr r16, TWINT
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the START condition has been transmitted
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from START go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, START
        brne error

        ; Load SLA_W into TWDR Register. Clear TWINT bit in TWCR to start transmission of address
        ; 0x44 = Address 0x22, write mode (R/W bit clear)
        _REPLACE SLA_W, 0x44
        ldi r16, SLA_W
        sts TWDR, r16
        ldi r16, TWINT
        sbr r16, TWEN
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the SLA+W has been transmitted, and ACK/NACK has been received.
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from MT_SLA_ACK go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, MT_SLA_ACK
        brne error

        ; Load DATA into TWDR Register. Clear TWINT bit in TWCR to start transmission of data
        _replace DATA, 0x55
        ldi r16, DATA
        sts TWDR, r16
        ldi r16, TWINT
        sbr r16, TWEN
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the DATA has been transmitted, and ACK/NACK has been received
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from MT_DATA_ACK go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, MT_DATA_ACK
        brne error

        ; Transmit STOP condition
        ldi r16, TWINT
        sbr r16, TWEN
        sbr r16, TWSTO
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the STOP condition has been sent
        call wait_for_twint

        ; Check value of TWI Status Register. The masked value should be 0xf8 once done
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, 0xf8
        brne error

        ; Indicate success by loading 0x42 into r17
        ldi r17, 0x42

        loop:
        jmp loop

        ; Busy-waits for the TWINT flag to be set
        wait_for_twint:
        lds r16, TWCR
        andi r16, TWINT
        breq wait_for_twint
        ret

        ; In case of an error, toggle a breakpoint
        error:
        break
";

/// The program of the test that receives two bytes from a slave.
const RECEIVE: &str = "
        ; TWSR states
        _REPLACE START, 0x8         ; TWI start
        _REPLACE MT_SLAR_ACK, 0x40  ; Slave Adresss ACK has been received
        _REPLACE MT_DATA_RECV, 0x50 ; Data has been received
        _REPLACE MT_DATA_RECV_NACK, 0x58 ; Data has been received, NACK has been returned

        ; Send start condition
        ldi r16, TWEN
        sbr r16, TWSTA
        sbr r16, TWINT
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the START condition has been transmitted
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from START go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        ldi r18, START
        cpse r16, r18
        jmp error   ; only jump if r16 != r18 (START)

        ; Load SLA_R into TWDR Register. Clear TWINT bit in TWCR to start transmission of address
        ; 0xa1 = Address 0x50, read mode (R/W bit set)
        _REPLACE SLA_R, 0xa1
        ldi r16, SLA_R
        sts TWDR, r16
        ldi r16, TWINT
        sbr r16, TWEN
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the SLA+W has been transmitted, and ACK/NACK has been received.
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from MT_SLA_ACK go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, MT_SLAR_ACK
        brne error

        ; Clear TWINT bit in TWCR to receive the next byte, set TWEA to send ACK
        ldi r16, TWINT
        sbr r16, TWEA
        sbr r16, TWEN
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the DATA has been received, and ACK has been transmitted
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from MT_DATA_RECV go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, MT_DATA_RECV
        brne error

        ; Validate that we recieved the desired data - first byte should be 0x66
        lds r16, TWDR
        cpi r16, 0x66
        brne error

        ; Clear TWINT bit in TWCR to receive the next byte, this time we don't ACK
        ldi r16, TWINT
        sbr r16, TWEN
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the DATA has been received, and NACK has been transmitted
        call wait_for_twint

        ; Check value of TWI Status Register. Mask prescaler bits. If status different from MT_DATA_RECV_NACK go to ERROR
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, MT_DATA_RECV_NACK
        brne error

        ; Validate that we recieved the desired data - second byte should be 0x77
        lds r16, TWDR
        cpi r16, 0x77
        brne error

        ; Transmit STOP condition
        ldi r16, TWINT
        sbr r16, TWEN
        sbr r16, TWSTO
        sts TWCR, r16

        ; Wait for TWINT Flag set. This indicates that the STOP condition has been sent
        call wait_for_twint

        ; Check value of TWI Status Register. The masked value should be 0xf8 once done
        lds r16, TWSR
        andi r16, 0xf8
        cpi r16, 0xf8
        brne error

        ; Indicate success by loading 0x42 into r17
        ldi r17, 0x42

        loop:
        jmp loop

        ; Busy-waits for the TWINT flag to be set
        wait_for_twint:
        lds r16, TWCR
        andi r16, TWINT
        breq wait_for_twint
        ret

        ; In case of an error, toggle a breakpoint
        error:
        break
";

/// should successfully transmit a byte to a slave
#[test]
fn should_successfully_transmit_a_byte_to_a_slave() {
    // based on the example in page 225 of the datasheet:
    // https://ww1.microchip.com/downloads/en/DeviceDoc/ATmega48A-PA-88A-PA-168A-PA-328-P-DS-DS40002061A.pdf
    let mut avr = master(TRANSMIT);

    // Step 1: wait for start condition
    run_instructions(&mut avr, 4);
    assert_eq!(actions(&mut avr), [TwiAction::Start { repeated: false }]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, Twi::complete_start);

    // Step 2: wait for slave connect in write mode
    run_instructions(&mut avr, 16);
    let connect = TwiAction::Connect {
        address: 0x22,
        write: true,
    };
    assert_eq!(actions(&mut avr), [connect]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, |twi, cpu| twi.complete_connect(cpu, true));

    // Step 3: wait for first data byte
    run_instructions(&mut avr, 16);
    assert_eq!(actions(&mut avr), [TwiAction::Write { value: 0x55 }]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, |twi, cpu| twi.complete_write(cpu, true));

    // Step 4: wait for stop condition
    run_instructions(&mut avr, 16);
    assert_eq!(actions(&mut avr), [TwiAction::Stop]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, Twi::complete_stop);

    // Step 5: wait for the assembly code to indicate success by settings r17 to 0x42
    run_instructions(&mut avr, 16);
    assert_eq!(data(&avr, R17), 0x42);
}

/// should successfully receive a byte from a slave
#[test]
fn should_successfully_receive_a_byte_from_a_slave() {
    let mut avr = master(RECEIVE);

    // Step 1: wait for start condition
    run_instructions(&mut avr, 4);
    assert_eq!(actions(&mut avr), [TwiAction::Start { repeated: false }]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, Twi::complete_start);

    // Step 2: wait for slave connect in read mode
    run_instructions(&mut avr, 16);
    let connect = TwiAction::Connect {
        address: 0x50,
        write: false,
    };
    assert_eq!(actions(&mut avr), [connect]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, |twi, cpu| twi.complete_connect(cpu, true));

    // Step 3: send the first byte to the master, expect ack
    run_instructions(&mut avr, 16);
    assert_eq!(actions(&mut avr), [TwiAction::Read { ack: true }]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, |twi, cpu| twi.complete_read(cpu, 0x66));

    // Step 4: send the first byte to the master, expect nack
    run_instructions(&mut avr, 16);
    assert_eq!(actions(&mut avr), [TwiAction::Read { ack: false }]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, |twi, cpu| twi.complete_read(cpu, 0x77));

    // Step 5: wait for stop condition
    run_instructions(&mut avr, 24);
    assert_eq!(actions(&mut avr), [TwiAction::Stop]);

    run_instructions(&mut avr, 16);
    complete(&mut avr, Twi::complete_stop);

    // Step 6: wait for the assembly code to indicate success by settings r17 to 0x42
    run_instructions(&mut avr, 16);
    assert_eq!(data(&avr, R17), 0x42);
}
