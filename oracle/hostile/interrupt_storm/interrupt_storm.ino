// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: a low-level interrupt whose pin stays low and whose handler does
// nothing, so that the program never gets past it.
#include <avr/interrupt.h>
#include <avr/io.h>

EMPTY_INTERRUPT(INT0_vect);

int main(void) {
  EICRA = 0;
  EIMSK = _BV(INT0);
  sei();
  for (;;) {
  }
}
