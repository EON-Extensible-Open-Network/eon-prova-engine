; SPDX-License-Identifier: AGPL-3.0-or-later
; SPDX-FileCopyrightText: 2026 EON contributors
;
; Timer1 fast PWM 10-bit prescaler 1 on OC1A/OC1B, timer2 fast PWM /1 on OC2A, timer0 phase-correct /8 on OC0A
  ldi r16, 0xff
  out 0x04, r16
  out 0x0a, r16
  ldi r16, 0xa3
  sts 0x80, r16
  ldi r16, 0x09
  sts 0x81, r16
  ldi r16, 0x01
  sts 0x89, r16
  ldi r16, 0x40
  sts 0x88, r16
  ldi r16, 0x00
  sts 0x8b, r16
  ldi r16, 0x33
  sts 0x8a, r16
  ldi r16, 0x83
  sts 0xb0, r16
  ldi r16, 0x60
  sts 0xb3, r16
  ldi r16, 0x01
  sts 0xb1, r16
  ldi r16, 0x81
  out 0x24, r16
  ldi r16, 0x50
  out 0x27, r16
  ldi r16, 0x02
  out 0x25, r16
loop:
  inc r17
  add r18, r17
  sts 0x0200, r18
  lds r19, 0x84
  lds r20, 0x85
  rjmp loop
