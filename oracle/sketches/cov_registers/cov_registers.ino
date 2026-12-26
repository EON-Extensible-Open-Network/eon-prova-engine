// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Every I/O address is written with three values and read back after each,
// reserved addresses included, with interrupts off. What was read is sent over
// the serial port. Left alone: SP and SREG, which would end the program, and
// WDTCSR and CLKPR, which change its timing (cov_wdt_clkpr has them).
#include <avr/interrupt.h>
#include <avr/io.h>

static const uint8_t VALUES[] = {0x5A, 0xA5, 0x00};

static uint8_t seen[(0x100 - 0x23) * sizeof VALUES];

static bool leftAlone(uint8_t address) { return address >= 0x5D && address <= 0x61; }

int main(void) {
  cli();
  uint16_t n = 0;
  for (uint16_t address = 0x23; address < 0x100; address++) {
    if (leftAlone(address)) continue;
    volatile uint8_t *reg = reinterpret_cast<volatile uint8_t *>(address);
    for (uint8_t value : VALUES) {
      *reg = value;
      seen[n++] = *reg;
    }
  }

  // Once more, reading only: what the registers hold after all the others
  // were written.
  UCSR0B = 0;
  UCSR0A = _BV(U2X0);
  UCSR0C = _BV(UCSZ01) | _BV(UCSZ00);
  UBRR0 = 0;
  UCSR0B = _BV(TXEN0);
  for (uint16_t i = 0; i < n; i++) {
    while (!(UCSR0A & _BV(UDRE0))) {
    }
    UDR0 = seen[i];
  }
  for (uint16_t address = 0x23; address < 0x100; address++) {
    while (!(UCSR0A & _BV(UDRE0))) {
    }
    UDR0 = *reinterpret_cast<volatile uint8_t *>(address);
  }
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = '.';
  for (;;) {
  }
}
