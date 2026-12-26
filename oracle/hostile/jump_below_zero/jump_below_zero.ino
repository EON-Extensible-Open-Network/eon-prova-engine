// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: a relative jump to before address 0.
int main(void) {
  __asm__ volatile(".word 0xC800");  // rjmp .-4096
  for (;;) {
  }
}
