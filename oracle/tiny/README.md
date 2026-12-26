<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# A program that needs no toolchain

`tiny.hex` is eleven words written by hand, so that a reader of records can be
tested with what is in the repository alone. Its records are
`../records/tiny.original.rec` and `.patched.rec`, made with a state hash at
every instruction.

| Word address | Words | Instruction |
|---|---|---|
| 0 | `E200` | `ldi r16, 0x20` |
| 1 | `B904` | `out DDRB, r16` |
| 2 | `E008` | `ldi r16, 0x08` |
| 3 | `9300 00C1` | `sts UCSR0B, r16` (TXEN0) |
| 5 | `E408` | `ldi r16, 'H'` |
| 6 | `9300 00C6` | `sts UDR0, r16` |
| 8 | `9A1D` | `sbi PINB, 5` (the loop) |
| 9 | `B119` | `in r17, PIND` |
| 10 | `CFFD` | `rjmp` to word 8 |
