// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The programs of the boards, in assembler.

/// Sets up the serial port: 144 cycles for each bit, which is 111 111 baud, and `format` in UCSR0C.
pub fn serial(format: u8) -> String {
    format!(
        "ldi r16, 0x18
        sts 0xc1, r16 ; UCSR0B: receiver and transmitter on
        ldi r16, {format}
        sts 0xc2, r16 ; UCSR0C
        ldi r16, 8
        sts 0xc4, r16 ; UBRR0L
        sbi 0x04, 5 ; pin 13 is an output
"
    )
}

pub const EIGHT_N_ONE: u8 = 0x06;

/// Adds one to each byte it gets and sends it on. At a byte that has no stop bit it gives up and lights the
/// LED. `first`: this one begins, with the byte 1.
pub fn ping_pong(first: bool, format: u8) -> String {
    let begin = if first {
        "ldi r18, 1\n rjmp send"
    } else {
        "rjmp wait"
    };
    format!(
        "{}
        {begin}
wait:   lds r17, 0xc0
        sbrs r17, 7 ; RXC
        rjmp wait
        lds r18, 0xc6
        andi r17, 0x14 ; FE, UPE
        brne wrong
        inc r18
send:   lds r17, 0xc0
        sbrs r17, 5 ; UDRE
        rjmp send
        sts 0xc6, r18
        rjmp wait
wrong:  sbi 0x05, 5
        rjmp wrong
",
        serial(format)
    )
}

/// Sends back what it gets, from the interrupt.
pub fn echo() -> String {
    format!(
        "rjmp start
        _LOC 0x48
        push r17
        lds r17, 0xc6
        sts 0xc6, r17
        pop r17
        reti
start:  {}
        ldi r16, 0x98 ; and its interrupt
        sts 0xc1, r16
        sei
loop:   sbi 0x03, 5
        rjmp loop
",
        serial(EIGHT_N_ONE)
    )
}

/// Pin 13 changes every `count` times 4 + 3 cycles.
pub fn blink(count: u8) -> String {
    format!(
        "sbi 0x04, 5
loop:   ldi r16, {count}
wait:   nop
        dec r16
        brne wait
        sbi 0x03, 5
        rjmp loop
"
    )
}
