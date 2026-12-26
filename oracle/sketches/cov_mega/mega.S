; SPDX-License-Identifier: AGPL-3.0-or-later
; SPDX-FileCopyrightText: 2026 EON contributors
;
; Calls and jumps above 128 KB, ELPM across a 64 KB boundary and a watchdog
; interrupt that pushes a three-byte return address. A checksum is kept in r3:r2.

#include <avr/io.h>

#define RAMPZ_IO _SFR_IO_ADDR(RAMPZ)
#define EIND_IO  _SFR_IO_ADDR(EIND)

.macro FOLD reg
  lsl r2
  rol r3
  adc r2, r4
  eor r2, \reg
.endm

; fold the byte on top of the stack area, where the last call left its address
.macro PEEKSTACK
  in r28, _SFR_IO_ADDR(SPL)
  in r29, _SFR_IO_ADDR(SPH)
.irp offset, 0,1,2
  ldd r19, Y+1
  FOLD r19
  adiw r28, 1
.endr
.endm

.section .eontable, "ax", @progbits
.global far_table
far_table:
  .byte 0x45, 0x4f, 0x4e, 0x20, 0x50, 0x72, 0x6f, 0x76, 0x61, 0x32, 0x35, 0x36
.equ NFAR, 12

.section .eonhigh, "ax", @progbits
.global high_leaf
high_leaf:
  inc r16
  PEEKSTACK
  ret

.global high_reti
high_reti:
  inc r16
  reti

.global high_jumped
high_jumped:
  subi r16, -10
  rcall high_leaf       ; a relative call above 128 KB
  call high_leaf        ; an absolute one
  call low_leaf         ; and back down
  jmp back_low

.section .text

low_leaf:
  subi r16, -3
  PEEKSTACK
  ret

.global __vector_12     ; watchdog
__vector_12:
  push r16
  in r16, _SFR_IO_ADDR(SREG)
  push r16
  PEEKSTACK
  call high_leaf
  inc r20
  FOLD r20
  pop r16
  out _SFR_IO_ADDR(SREG), r16
  pop r16
  reti

.global mega_main
mega_main:
  clr r1
  clr r2
  clr r3
  clr r4
  clr r16
  clr r20

  call high_leaf
  rcall low_leaf
  FOLD r16

  ldi r30, lo8(pm(high_leaf))
  ldi r31, hi8(pm(high_leaf))
  ldi r17, hh8(pm(high_leaf))
  out EIND_IO, r17
  eicall
  FOLD r16
  call high_reti
  cli
  ldi r30, lo8(pm(high_jumped))
  ldi r31, hi8(pm(high_jumped))
  ldi r17, hh8(pm(high_jumped))
  out EIND_IO, r17
  eijmp
  clr r16               ; never run
back_low:
  FOLD r16
  out EIND_IO, r1
  ldi r30, lo8(pm(low_leaf))
  ldi r31, hi8(pm(low_leaf))
  icall
  FOLD r16
  ldi r30, lo8(pm(after_ijmp))
  ldi r31, hi8(pm(after_ijmp))
  ijmp
  clr r16               ; never run
after_ijmp:

  ; ELPM, starting six bytes below a 64 KB boundary
  ldi r17, hh8(far_table)
  out RAMPZ_IO, r17
  ldi r30, lo8(far_table)
  ldi r31, hi8(far_table)
  ldi r24, NFAR
1:
  elpm
  FOLD r0
  elpm r16, Z
  FOLD r16
  elpm r17, Z+
  FOLD r17
  in r18, RAMPZ_IO
  FOLD r18
  FOLD r30
  dec r24
  brne 1b

  ; LPM still reads the lowest 64 KB
  ldi r30, lo8(low_leaf)
  ldi r31, hi8(low_leaf)
  lpm r16, Z+
  FOLD r16
  lpm
  FOLD r0

  ; a watchdog interrupt: CLKPR /256 makes 16 ms short
  ldi r17, 0x80
  sts CLKPR, r17
  ldi r17, 8
  sts CLKPR, r17
  wdr
  ldi r17, _BV(WDCE) | _BV(WDE)
  sts WDTCSR, r17
  ldi r17, _BV(WDIE)
  sts WDTCSR, r17
  sei
2:
  cpi r20, 3
  brne 2b
  cli
  sts WDTCSR, r1

  sts 0x0300, r2
  sts 0x0301, r3
  sts 0x0302, r16
9:
  rjmp 9b
