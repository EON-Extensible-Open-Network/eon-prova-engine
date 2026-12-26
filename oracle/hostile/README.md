<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# Hostile firmware

These programs **must not crash us**: no panic, no hang, no unbounded memory,
whatever they do. They have no expected record and are not part of the
comparison with avr8js: what a chip does here is often undefined, and avr8js
itself is not a reference for it. `node build.mjs` builds them with the others,
into `build/`.

| Sketch | What it does | avr8js 0.21.1 |
|---|---|---|
| `jump_nowhere` | `ijmp` into erased flash and beyond the end of flash | runs on; the address wraps at the end of flash |
| `jump_below_zero` | `rjmp` to before address 0 | the program counter stays negative and counts up through nothing; the chip would wrap |
| `stack_over_registers` | the stack in the I/O registers, growing without end | runs on |
| `stack_underflow` | `ret`, `reti` and `pop` past the end of RAM | the program counter becomes `NaN` and stays there |
| `wild_store` | every load and store form beyond RAM and below 0 | runs on; stores beyond RAM are ignored |
| `interrupt_storm` | a level interrupt that is never released | runs on |
| `watchdog_storm` | a watchdog reset every 1000 cycles, for ever | runs on |
| `self_clock` | a timer clocked by its own output (deviation D6) | `RangeError: Maximum call stack size exceeded` after 16 instructions |
| `bad_opcodes` | words that are no instruction | runs on; an unknown word does nothing |
