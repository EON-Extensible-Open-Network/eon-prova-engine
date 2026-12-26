// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: jumps to addresses with no program, inside and beyond the flash.
#include <avr/io.h>

uint8_t turn __attribute__((section(".noinit")));

int main(void) {
  void (*target)() = reinterpret_cast<void (*)()>(++turn & 1 ? 0x3F00 : 0xFFFF);
  target();
  for (;;) {
  }
}
