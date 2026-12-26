// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile (avr8js deviation D6): timer 0 counts the pin T0 = PD4 while its
// compare output is on the same port and is driven on every count.
#include <avr/io.h>

int main(void) {
  DDRD = _BV(4) | _BV(6);
  OCR0A = 0;
  // fast PWM with TOP = OCR0A = 0: every count overflows and drives OC0B = PD5
  TCCR0A = _BV(COM0B1) | _BV(WGM01) | _BV(WGM00);
  TCCR0B = _BV(WGM02) | 7;  // external clock, rising edge
  for (;;) {
    PIND = _BV(4);
  }
}
