// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: the stack is moved into the I/O registers and grows without end,
// over SREG, SP itself, the registers and below address 0.
#include <avr/io.h>

int main(void) {
  __asm__ volatile(
      "ldi r16, 0x70\n"
      "out 0x3d, r16\n"
      "ldi r16, 0x00\n"
      "out 0x3e, r16\n"
      "1: rcall 2f\n"
      "2: push r16\n"
      "inc r16\n"
      "rjmp 1b\n");
  for (;;) {
  }
}
