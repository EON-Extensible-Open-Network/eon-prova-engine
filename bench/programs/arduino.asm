; SPDX-License-Identifier: AGPL-3.0-or-later
; SPDX-FileCopyrightText: 2026 EON contributors
;
; An Arduino-shaped program: timer0 overflow ISR keeping millis/micros, delay() built on a micros() loop,
; a UDRE-driven serial transmitter, LED toggle on PB5.
  jmp start
  nop
  nop
_loc 0x40
  jmp t0ovf
_loc 0x4c
  jmp udre
_loc 0x80
start:
  eor r1, r1
  out 0x3f, r1
  ldi r28, 0xff
  ldi r29, 0x08
  out 0x3e, r29
  out 0x3d, r28
  ldi r24, 3
  out 0x24, r24      ; TCCR0A fast pwm
  out 0x25, r24      ; TCCR0B /64
  ldi r24, 1
  sts 0x6e, r24      ; TOIE0
  sbi 0x04, 5        ; DDRB5
  ldi r24, 2
  sts 0xc0, r24      ; U2X
  ldi r24, 16
  sts 0xc4, r24      ; 115200
  ldi r24, 0x08
  sts 0xc1, r24
  sei
loop:
  sbi 0x03, 5        ; toggle LED
  rcall print
  ldi r22, 0xe8
  ldi r23, 0x03
  rcall delay
  rjmp loop
print:
  ldi r24, 0
  sts 0x0300, r24    ; index
  ldi r24, 0x28
  sts 0xc1, r24      ; TXEN | UDRIE
  ret
micros:              ; -> r24..r27
  in r18, 0x3f
  cli
  lds r24, 0x0200
  lds r25, 0x0201
  lds r26, 0x0202
  lds r27, 0x0203
  in r19, 0x26
  sbis 0x15, 0
  rjmp m1
  cpi r19, 0xff
  breq m1
  adiw r24, 1
  adc r26, r1
  adc r27, r1
m1:
  out 0x3f, r18
  mov r27, r26
  mov r26, r25
  mov r25, r24
  mov r24, r19
  ldi r20, 2
m2:
  add r24, r24
  adc r25, r25
  adc r26, r26
  adc r27, r27
  dec r20
  brne m2
  ret
delay:               ; r23:r22 = ms
  rcall micros
  movw r8, r24
  movw r10, r26
d1:
  rcall micros
  sub r24, r8
  sbc r25, r9
  sbc r26, r10
  sbc r27, r11
  cpi r24, 0xe8
  ldi r20, 0x03
  cpc r25, r20
  cpc r26, r1
  cpc r27, r1
  brcs d1
  ldi r20, 0xe8
  add r8, r20
  ldi r20, 0x03
  adc r9, r20
  adc r10, r1
  adc r11, r1
  subi r22, 1
  sbci r23, 0
  brne d1
  ret
t0ovf:
  push r1
  push r0
  in r0, 0x3f
  push r0
  eor r1, r1
  push r24
  push r25
  push r26
  push r27
  lds r24, 0x0204
  lds r25, 0x0205
  lds r26, 0x0206
  lds r27, 0x0207
  adiw r24, 1
  adc r26, r1
  adc r27, r1
  sts 0x0204, r24
  sts 0x0205, r25
  sts 0x0206, r26
  sts 0x0207, r27
  lds r24, 0x0200
  lds r25, 0x0201
  lds r26, 0x0202
  lds r27, 0x0203
  adiw r24, 1
  adc r26, r1
  adc r27, r1
  sts 0x0200, r24
  sts 0x0201, r25
  sts 0x0202, r26
  sts 0x0203, r27
  pop r27
  pop r26
  pop r25
  pop r24
  pop r0
  out 0x3f, r0
  pop r0
  pop r1
  reti
udre:
  push r24
  in r24, 0x3f
  push r24
  push r25
  lds r24, 0x0300
  inc r24
  sts 0x0300, r24
  ldi r25, 0x40
  add r25, r24
  sts 0xc6, r25
  cpi r24, 10
  brne u1
  ldi r25, 0x08
  sts 0xc1, r25
u1:
  pop r25
  pop r24
  out 0x3f, r24
  pop r24
  reti
