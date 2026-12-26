; SPDX-License-Identifier: AGPL-3.0-or-later
; SPDX-FileCopyrightText: 2026 EON contributors
;
; Executes every instruction of the ATmega328P, and the four read-modify-write
; instructions avr8js also decodes. Every result and every SREG is folded into a
; checksum in r3:r2, so that one wrong flag changes every later state hash.
; r4 is always zero. The checksum is sent on the serial port at the end.

#include <avr/io.h>

#define SREG_IO  _SFR_IO_ADDR(SREG)
#define BUF      0x0300

.macro SETSREG value
  ldi r19, \value
  out SREG_IO, r19
.endm

; fold \reg and SREG
.macro MIX reg
  in r18, SREG_IO
  lsl r2
  rol r3
  adc r2, r4
  eor r2, \reg
  eor r3, r18
.endm

.macro FOLD reg
  lsl r2
  rol r3
  adc r2, r4
  eor r2, \reg
.endm

; a two-register operation on the pair r20 (a), r21 (b) with SREG preset r22
.macro OP2 insn
  mov r16, r20
  mov r17, r21
  out SREG_IO, r22
  \insn r16, r17
  MIX r16
.endm

.macro OPI insn, k
  mov r16, r20
  out SREG_IO, r22
  \insn r16, \k
  MIX r16
.endm

.macro OP1 insn
  mov r16, r20
  out SREG_IO, r22
  \insn r16
  MIX r16
.endm

.macro MULOP insn
  mov r16, r20
  mov r17, r21
  out SREG_IO, r22
  \insn r16, r17
  in r18, SREG_IO
  lsl r2
  rol r3
  eor r2, r0
  eor r3, r1
  eor r3, r18
.endm

.section .text

values:
  .byte 0x00, 0x01, 0x02, 0x07, 0x08, 0x0f, 0x10, 0x11
  .byte 0x3f, 0x40, 0x55, 0x7e, 0x7f, 0x80, 0x81, 0x8f
  .byte 0xaa, 0xbf, 0xc0, 0xe7, 0xf0, 0xf8, 0xfe, 0xff
.equ NVALUES, 24

words:
  .word 0x0000, 0x0001, 0x003f, 0x0040, 0x00ff, 0x0100, 0x7fc0, 0x7fff
  .word 0x8000, 0x8001, 0x803f, 0xff00, 0xffc0, 0xfffe, 0xffff, 0x1234
.equ NWORDS, 16

flash_bytes:
  .byte 0x45, 0x4f, 0x4e, 0x20, 0x50, 0x72, 0x6f, 0x76, 0x61, 0x21, 0xfe, 0x00
.equ NFLASH, 12
.balign 2

; ---------------------------------------------------------------- two operands
binary_sweep:
  ldi r24, 0            ; index of a
1:
  ldi r25, 0            ; index of b
2:
  ldi ZL, lo8(values)
  ldi ZH, hi8(values)
  add ZL, r24
  adc ZH, r4
  lpm r20, Z
  ldi ZL, lo8(values)
  ldi ZH, hi8(values)
  add ZL, r25
  adc ZH, r4
  lpm r21, Z
  ldi r22, 0x00         ; all flags clear
  rcall binary_ops
  ldi r22, 0x3f         ; C Z N V S H set
  rcall binary_ops
  inc r25
  cpi r25, NVALUES
  brne 2b
  inc r24
  cpi r24, NVALUES
  brne 1b
  ret

binary_ops:
  OP2 add
  OP2 adc
  OP2 sub
  OP2 sbc
  OP2 cp
  OP2 cpc
  OP2 and
  OP2 or
  OP2 eor
  OP2 mov
  MULOP mul
  MULOP muls
  MULOP mulsu
  MULOP fmul
  MULOP fmuls
  MULOP fmulsu
  clr r1
  ret

; ---------------------------------------------------------------- one operand
unary_sweep:
  ldi r20, 0
1:
  ldi r22, 0x00
  rcall unary_ops
  ldi r22, 0x7f
  rcall unary_ops
  inc r20
  brne 1b
  ret

unary_ops:
  OP1 com
  OP1 neg
  OP1 inc
  OP1 dec
  OP1 lsr
  OP1 ror
  OP1 asr
  OP1 swap
  OPI subi, 0x00
  OPI subi, 0x01
  OPI subi, 0x80
  OPI sbci, 0x00
  OPI sbci, 0x7f
  OPI andi, 0x5a
  OPI ori, 0x81
  OPI cpi, 0x00
  OPI cpi, 0x80
  OPI cpi, 0xff
  ; BST each bit, BLD it into another register at another bit
  ldi r17, 0x5a
  out SREG_IO, r22
  bst r20, 0
  bld r17, 7
  bst r20, 1
  bld r17, 6
  bst r20, 2
  bld r17, 5
  bst r20, 3
  bld r17, 4
  bst r20, 4
  bld r17, 3
  bst r20, 5
  bld r17, 2
  bst r20, 6
  bld r17, 1
  bst r20, 7
  bld r17, 0
  MIX r17
  ret

; ---------------------------------------------------------------- 16 bit
word_sweep:
  ldi r24, 0
1:
  mov r16, r24
  lsl r16
  ldi ZL, lo8(words)
  ldi ZH, hi8(words)
  add ZL, r16
  adc ZH, r4
  lpm r20, Z+
  lpm r21, Z
  ldi r22, 0x00
  rcall word_ops
  ldi r22, 0x3f
  rcall word_ops
  inc r24
  cpi r24, NWORDS
  brne 1b
  ret

.macro WORDOP insn, pair, high, k
  movw \pair, r20
  out SREG_IO, r22
  \insn \pair, \k
  MIX \pair
  FOLD \high
.endm

word_ops:
  push r24
  push r25
  WORDOP adiw, r24, r25, 0
  WORDOP adiw, r24, r25, 1
  WORDOP adiw, r26, r27, 33
  WORDOP adiw, r28, r29, 63
  WORDOP sbiw, r24, r25, 0
  WORDOP sbiw, r26, r27, 1
  WORDOP sbiw, r28, r29, 33
  WORDOP sbiw, r30, r31, 63
  movw r6, r20          ; movw between low registers
  FOLD r6
  FOLD r7
  pop r25
  pop r24
  ret

; ---------------------------------------------------------------- loads, stores
memory_forms:
  ldi XL, lo8(BUF)
  ldi XH, hi8(BUF)
  ldi r16, 0x11
  st X, r16
  st X+, r16
  inc r16
  st X+, r16
  inc r16
  st -X, r16
  ld r17, X
  FOLD r17
  ld r17, X+
  FOLD r17
  ld r17, -X
  FOLD r17

  ldi YL, lo8(BUF+8)
  ldi YH, hi8(BUF+8)
  ldi r16, 0x21
  st Y, r16
  st Y+, r16
  inc r16
  st Y+, r16
  inc r16
  st -Y, r16
  ld r17, Y
  FOLD r17
  ld r17, Y+
  FOLD r17
  ld r17, -Y
  FOLD r17
  std Y+1, r16
  std Y+7, r2
  std Y+8, r3
  std Y+32, r16
  std Y+63, r2
  ldd r17, Y+1
  FOLD r17
  ldd r17, Y+7
  FOLD r17
  ldd r17, Y+8
  FOLD r17
  ldd r17, Y+32
  FOLD r17
  ldd r17, Y+63
  FOLD r17

  ldi ZL, lo8(BUF+128)
  ldi ZH, hi8(BUF+128)
  ldi r16, 0x31
  st Z, r16
  st Z+, r16
  inc r16
  st Z+, r16
  inc r16
  st -Z, r16
  ld r17, Z
  FOLD r17
  ld r17, Z+
  FOLD r17
  ld r17, -Z
  FOLD r17
  std Z+2, r16
  std Z+15, r2
  std Z+40, r3
  std Z+63, r16
  ldd r17, Z+2
  FOLD r17
  ldd r17, Z+15
  FOLD r17
  ldd r17, Z+40
  FOLD r17
  ldd r17, Z+63
  FOLD r17

  sts BUF+200, r2
  lds r17, BUF+200
  FOLD r17
  push r2
  push r3
  pop r16
  pop r17
  FOLD r16
  FOLD r17

  ; registers and I/O through pointers and direct addresses
  ldi XL, 16
  ldi XH, 0
  ldi r16, 0x9c
  ld r17, X             ; reads r16
  FOLD r17
  ldi r17, 0x66
  st X, r17             ; writes r16
  FOLD r16
  lds r17, 0x0005       ; reads r5
  FOLD r17
  ldi YL, lo8(0x0023)   ; PINB, DDRB, PORTB as memory
  ldi YH, hi8(0x0023)
  ldi r16, 0x3f
  std Y+1, r16          ; DDRB
  ldi r16, 0x15
  std Y+2, r16          ; PORTB
  ld r17, Y             ; PINB
  FOLD r17
  st Y, r16             ; writing PINB toggles PORTB
  ldd r17, Y+2
  FOLD r17
  sts 0x003e, r16       ; GPIOR0
  lds r17, 0x003e
  FOLD r17

  ; the data space beyond the registers: last RAM byte
  sts RAMEND-64, r3
  lds r17, RAMEND-64
  FOLD r17
  ret

; ---------------------------------------------------------------- program memory
program_memory:
  ldi ZL, lo8(flash_bytes)
  ldi ZH, hi8(flash_bytes)
  ldi r24, NFLASH
1:
  lpm
  FOLD r0
  lpm r16, Z
  FOLD r16
  lpm r17, Z+
  FOLD r17
  FOLD ZL
  dec r24
  brne 1b
  ret

; ---------------------------------------------------------------- calls, jumps
leaf:
  inc r16
  ret

leaf_reti:
  inc r16
  reti

flow_forms:
  clr r16
  rcall leaf
  call leaf
  ldi ZL, lo8(pm(leaf))
  ldi ZH, hi8(pm(leaf))
  icall
  call leaf_reti        ; sets I
  cli
  rcall leaf_reti
  cli
  ldi ZL, lo8(pm(via_ijmp))
  ldi ZH, hi8(pm(via_ijmp))
  ijmp
  ldi r16, 0            ; never run
via_ijmp:
  subi r16, -10
  jmp via_jmp
  ldi r16, 0            ; never run
via_jmp:
  rjmp 2f
1:
  subi r16, -20
  rjmp 3f
2:
  rjmp 1b
3:
  ; a computed jump: push an address and return to it
  ldi r17, lo8(pm(via_ret))
  push r17
  ldi r17, hi8(pm(via_ret))
  push r17
  ret
  ldi r16, 0            ; never run
via_ret:
  FOLD r16
  ; nested calls
  ldi r17, 6
  rcall recurse
  FOLD r16
  ret

recurse:
  inc r16
  dec r17
  breq 1f
  call recurse
1:
  ret

; ---------------------------------------------------------------- skips
; each skip form, over a one-word and a two-word instruction, taken and not
skip_forms:
  clr r16
  clr r17
  ldi r20, 5
  ldi r21, 5
  ldi r22, 6
  cpse r20, r21         ; taken, one word
  subi r16, -1
  cpse r20, r22         ; not taken
  subi r16, -2
  cpse r20, r21         ; taken, two words
  sts BUF+210, r20
  cpse r20, r22
  sts BUF+211, r20
  cpse r20, r21
  call skipped_helper
  cpse r20, r21
  jmp skip_bad

  ldi r20, 0xa5
.irp bit, 0,1,2,3,4,5,6,7
  sbrc r20, \bit
  inc r16
  sbrs r20, \bit
  inc r17
  sbrc r20, \bit
  sts BUF+212, r16
  sbrs r20, \bit
  lds r17, BUF+212
.endr
  FOLD r16
  FOLD r17

  ldi r20, 0xff
  out _SFR_IO_ADDR(DDRC), r20
  ldi r20, 0x2a
  out _SFR_IO_ADDR(PORTC), r20
  clr r16
.irp bit, 0,1,2,3,4,5
  sbic _SFR_IO_ADDR(PINC), \bit
  subi r16, -1
  sbis _SFR_IO_ADDR(PINC), \bit
  subi r16, -16
  sbic _SFR_IO_ADDR(PINC), \bit
  sts BUF+213, r16
  sbis _SFR_IO_ADDR(PINC), \bit
  sts BUF+214, r16
.endr
  FOLD r16

  ; SBI, CBI and the pins
  sbi _SFR_IO_ADDR(DDRB), 0
  sbi _SFR_IO_ADDR(PORTB), 0
  cbi _SFR_IO_ADDR(PORTB), 0
  sbi _SFR_IO_ADDR(PINB), 0
  sbi _SFR_IO_ADDR(PINB), 0
  cbi _SFR_IO_ADDR(DDRB), 0
  in r16, _SFR_IO_ADDR(PINB)
  FOLD r16
  ldi r20, 0
  out _SFR_IO_ADDR(DDRC), r20
  ret

skipped_helper:
  ret
skip_bad:
  rjmp skip_bad

; ---------------------------------------------------------------- branches
.macro BRANCHBIT bit, preset
  SETSREG \preset
  brbs \bit, 1f
  subi r16, -1
1:
  SETSREG \preset
  brbc \bit, 2f
  subi r16, -3
2:
.endm

branch_forms:
  clr r16
.irp bit, 0,1,2,3,4,5,6,7
  BRANCHBIT \bit, 0x00
  BRANCHBIT \bit, 0xff
  cli
  FOLD r16
.endr
  ; a backward branch, far enough to use negative offsets
  ldi r17, 40
3:
  subi r16, -7
  dec r17
  brne 3b
  FOLD r16
  ret

; ---------------------------------------------------------------- flags, others
flag_forms:
  SETSREG 0x00
  sec
  MIX r4
  sez
  MIX r4
  sen
  MIX r4
  sev
  MIX r4
  ses
  MIX r4
  seh
  MIX r4
  set
  MIX r4
  sei
  MIX r4
  clc
  MIX r4
  clz
  MIX r4
  cln
  MIX r4
  clv
  MIX r4
  cls
  MIX r4
  clh
  MIX r4
  clt
  MIX r4
  cli
  MIX r4
  ret

misc_forms:
  nop
  wdr
  sleep                 ; sleep is not enabled: a no-op on the chip too
  ldi r16, _BV(SE)
  out _SFR_IO_ADDR(SMCR), r16
  sleep                 ; no interrupt will wake a real chip; avr8js goes on
  out _SFR_IO_ADDR(SMCR), r4
  break
  ; SPM with self-programming not enabled does nothing
  clr r0
  clr r1
  ldi ZL, 0
  ldi ZH, 0x7e
  spm
  .word 0x95f8          ; SPM Z+: not on this chip, avr8js decodes it
  FOLD ZL
  clr r1
  ; XCH, LAS, LAC, LAT: not on this chip, avr8js decodes them
  ldi ZL, lo8(BUF+220)
  ldi ZH, hi8(BUF+220)
  ldi r16, 0x3c
  st Z, r16
  ldi r16, 0x0f
  .word 0x9304          ; xch Z, r16
  FOLD r16
  ldi r16, 0x81
  .word 0x9305          ; las Z, r16
  FOLD r16
  ldi r16, 0x03
  .word 0x9306          ; lac Z, r16
  FOLD r16
  ldi r16, 0xff
  .word 0x9307          ; lat Z, r16
  FOLD r16
  ld r16, Z
  FOLD r16
  ret

send:
1:
  lds r16, UCSR0A
  sbrs r16, UDRE0
  rjmp 1b
  sts UDR0, r17
  ret

.global isa_main
isa_main:
  clr r1
  clr r4
  clr r2
  clr r3
  rcall flag_forms
  rcall branch_forms
  rcall skip_forms
  rcall flow_forms
  rcall program_memory
  rcall memory_forms
  rcall misc_forms
  rcall word_sweep
  rcall unary_sweep
  rcall binary_sweep
  clr r1
  ldi r16, _BV(TXEN0)
  sts UCSR0B, r16
  mov r17, r3
  rcall send
  mov r17, r2
  rcall send
  ldi r17, '.'
  rcall send
9:
  rjmp 9b
