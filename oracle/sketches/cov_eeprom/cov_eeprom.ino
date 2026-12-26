// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: EEPROM read, write and erase in every programming mode, the timing
// rules of EEMPE, and writing by interrupt.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint16_t next = 0;
volatile uint16_t ready = 0;
volatile uint16_t sum;

static void mix(uint8_t v) { sum = sum * 31 + v; }

static void wait() {
  while (EECR & _BV(EEPE)) mix(1);
}

static void write(uint16_t address, uint8_t value, uint8_t mode) {
  wait();
  EEAR = address;
  EEDR = value;
  EECR = mode << EEPM0 | _BV(EEMPE);
  EECR |= _BV(EEPE);
}

static uint8_t read(uint16_t address) {
  wait();
  EEAR = address;
  EECR |= _BV(EERE);
  return EEDR;
}

// Writes eight bytes from the ready interrupt. The handler checks EEPE itself:
// avr8js keeps the request pending while a write is under way.
ISR(EE_READY_vect) {
  ready++;
  if (EECR & _BV(EEPE)) return;
  if (next < 8) {
    EEAR = 100 + next;
    EEDR = 0x90 + next;
    EECR |= _BV(EEMPE);
    EECR |= _BV(EEPE);
    next++;
  } else {
    EECR &= ~_BV(EERIE);
  }
}

int main(void) {
  static const uint16_t WHERE[] = {0, 1, 2, 3, 511, 512, 1022, 1023};
  for (uint8_t i = 0; i < 8; i++) mix(read(WHERE[i]));  // all erased
  for (uint8_t i = 0; i < 8; i++) write(WHERE[i], i * 33 + 5, 0);  // erase and write
  for (uint8_t i = 0; i < 8; i++) mix(read(WHERE[i]));
  write(0, 0, 1);  // erase only
  mix(read(0));
  write(1, 0x0F, 2);  // write only: bits can only go to zero
  mix(read(1));
  write(2, 0x55, 3);  // reserved mode: nothing happens
  mix(read(2));
  // EEPE without EEMPE does nothing
  wait();
  EEAR = 3;
  EEDR = 0;
  EECR = _BV(EEPE);
  mix(EECR);
  mix(read(3));
  // EEMPE lasts four cycles
  EEDR = 0;
  EECR = _BV(EEMPE);
  __asm__ volatile("nop\n nop\n nop\n nop\n nop\n nop");
  EECR = _BV(EEPE);
  mix(read(3));
  // a write during a write is ignored
  write(4, 0x44, 0);
  EEDR = 0x99;
  EECR |= _BV(EEMPE);
  EECR |= _BV(EEPE);
  mix(read(4));
  mix(EEARL);
  mix(EEARH);
  // by interrupt
  wait();
  sei();
  EECR = _BV(EERIE);
  while (next < 8 || (EECR & _BV(EERIE))) {
  }
  for (uint8_t i = 0; i < 8; i++) mix(read(100 + i));
  UCSR0B = _BV(TXEN0);
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum >> 8;
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum;
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = ready;
  for (;;) {
  }
}
