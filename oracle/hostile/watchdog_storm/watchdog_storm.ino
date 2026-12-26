// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: asks for the shortest watchdog reset, with the clock slowed so that
// it comes after 1000 cycles, again after every restart.
#include <avr/io.h>

int main(void) {
  MCUSR = 0;
  CLKPR = _BV(CLKPCE);
  CLKPR = 8;
  WDTCSR = _BV(WDCE) | _BV(WDE);
  WDTCSR = _BV(WDE);
  for (;;) {
  }
}
