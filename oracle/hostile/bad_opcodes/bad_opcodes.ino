// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: words that are no instruction of this chip, among them the second
// half of a long instruction entered by a skip, and truncated ones at the end.
#include <avr/io.h>

int main(void) {
  __asm__ volatile(
      "1:\n"
      ".word 0xffff, 0x0001, 0x00ff, 0x9404, 0x9408 + 0x7f, 0x9509 + 2\n"
      ".word 0x9598, 0x95ff, 0x9003, 0x9208, 0xf808, 0xfe08, 0x95b8\n"
      "rjmp 1b\n");
  for (;;) {
  }
}
