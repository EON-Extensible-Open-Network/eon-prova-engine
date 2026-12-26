// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: SPI master in every mode, bit order and clock rate, polled and by
// interrupt, with a write collision.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint8_t block[20];
volatile uint8_t sent = 0;
volatile uint16_t sum;

ISR(SPI_STC_vect) {
  sum = sum * 31 + SPDR;
  if (sent < sizeof block) SPDR = block[sent++];
}

static uint8_t exchange(uint8_t c) {
  SPDR = c;
  while (!(SPSR & _BV(SPIF))) {
  }
  return SPDR;
}

int main(void) {
  DDRB = _BV(2) | _BV(3) | _BV(5);
  SPDR = 0x42;  // SPI off: the byte is only stored
  sum = SPDR;
  for (uint8_t setting = 0; setting < 64; setting++) {
    uint8_t mode = setting >> 4;          // CPOL, CPHA
    uint8_t order = (setting >> 3) & 1;   // DORD
    SPCR = _BV(SPE) | _BV(MSTR) | order << DORD | mode << CPHA | (setting & 3);
    SPSR = (setting >> 2) & 1;  // SPI2X
    sum = sum * 31 + exchange(setting * 7 + 1);
  }
  // collision: a second write while the first byte is on its way
  SPCR = _BV(SPE) | _BV(MSTR) | _BV(SPR1);
  SPDR = 0x11;
  SPDR = 0x22;
  sum = sum * 31 + SPSR;
  while (!(SPSR & _BV(SPIF))) {
  }
  sum = sum * 31 + SPSR + SPDR;
  SPDR = 0x33;  // the next write clears the collision flag
  sum = sum * 31 + SPSR;
  while (!(SPSR & _BV(SPIF))) {
  }
  SPSR = _BV(SPIF);  // write one to clear
  sum = sum * 31 + SPSR;
  // slave setting: avr8js moves the byte all the same
  SPCR = _BV(SPE);
  sum = sum * 31 + exchange(0x44);
  // by interrupt
  for (uint8_t i = 0; i < sizeof block; i++) block[i] = 200 - i * 9;
  sei();
  SPCR = _BV(SPE) | _BV(MSTR) | _BV(SPR0);
  SPSR = _BV(SPI2X);
  SPCR |= _BV(SPIE);
  SPDR = 0x55;
  while (sent < sizeof block) {
  }
  while (!(SPSR & _BV(SPIF)) && ++sent) {
  }
  UCSR0B = _BV(TXEN0);
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum >> 8;
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum;
  for (;;) {
  }
}
