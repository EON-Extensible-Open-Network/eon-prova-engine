// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: returns and pops with nothing on the stack, past the end of RAM.
int main(void) {
  __asm__ volatile(
      "1: pop r0\n"
      "pop r1\n"
      "rcall 2f\n"
      "rjmp 1b\n"
      "2: pop r2\n"
      "pop r2\n"
      "pop r2\n"
      "reti\n");
  for (;;) {
  }
}
