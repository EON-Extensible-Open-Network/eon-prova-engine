// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: the TWI registers by hand, polled and by interrupt, with every
// master status code.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint16_t sum;
volatile uint8_t step = 0;
volatile uint8_t finished = 0;
uint8_t codes[32];
uint8_t used = 0;

static void mix(uint8_t v) { sum = sum * 31 + v; }

static void command(uint8_t bits) {
  TWCR = bits | _BV(TWINT) | _BV(TWEN);
  while (!(TWCR & _BV(TWINT))) {
  }
  uint8_t status = TWSR & 0xF8;
  if (used < sizeof codes) codes[used++] = status;
  mix(status);
}

static void start() { command(_BV(TWSTA)); }
static void address(uint8_t a) {
  TWDR = a;
  command(0);
}
static void stop() {
  TWCR = _BV(TWINT) | _BV(TWSTO) | _BV(TWEN);
  while (TWCR & _BV(TWSTO)) {
  }
  mix(TWCR);
  mix(TWSR);
}

// Write two bytes, repeated start, read three, all from the interrupt.
ISR(TWI_vect) {
  uint8_t status = TWSR & 0xF8;
  mix(status);
  uint8_t go = _BV(TWINT) | _BV(TWEN) | _BV(TWIE);
  switch (status) {
    case 0x08:
      TWDR = 0x3C << 1;
      step = 0;
      TWCR = go;
      break;
    case 0x10:
      TWDR = 0x3C << 1 | 1;
      TWCR = go;
      break;
    case 0x18:
    case 0x28:
      if (step < 3) {
        TWDR = step == 0 ? 4 : 0x60 + step;
        step++;
        TWCR = go;
      } else {
        step = 0;
        TWCR = go | _BV(TWSTA);
      }
      break;
    case 0x40:
      TWCR = go | _BV(TWEA);
      break;
    case 0x50:
      mix(TWDR);
      TWCR = ++step < 2 ? go | _BV(TWEA) : go;
      break;
    case 0x58:
      mix(TWDR);
      finished = 1;
      TWCR = _BV(TWINT) | _BV(TWEN) | _BV(TWSTO);
      break;
    default:
      TWCR = _BV(TWINT) | _BV(TWEN);
      finished = 2;
  }
}

int main(void) {
  TWCR = _BV(TWINT) | _BV(TWSTA);  // not enabled: nothing happens
  mix(TWCR);
  mix(TWSR);
  for (uint8_t prescaler = 0; prescaler < 4; prescaler++) {
    TWSR = prescaler;
    TWBR = 12 + prescaler;
    start();
    address(0x3C << 1);  // present, write
    TWDR = 2;            // register
    command(0);
    TWDR = 0xA0 + prescaler;
    command(0);
    TWDR = 0xB0;
    command(0);
    start();  // repeated
    address(0x3C << 1 | 1);
    command(_BV(TWEA));
    mix(TWDR);
    command(0);  // the last byte, not acknowledged
    mix(TWDR);
    stop();
    // nobody there, to write and to read
    start();
    address(0x11 << 1);
    stop();
    start();
    address(0x11 << 1 | 1);
    stop();
    // a device that refuses data
    start();
    address(0x29 << 1);
    TWDR = 0;
    command(0);
    TWDR = 7;
    command(0);
    stop();
  }
  TWAR = 0x52;
  TWAMR = 0x06;
  mix(TWAR);
  // start and stop together
  command(_BV(TWSTA) | _BV(TWSTO));
  stop();
  // by interrupt
  sei();
  TWCR = _BV(TWINT) | _BV(TWSTA) | _BV(TWEN) | _BV(TWIE);
  while (!finished) {
  }
  while (TWCR & _BV(TWSTO)) {
  }
  UCSR0B = _BV(TXEN0);
  for (uint8_t i = 0; i < used; i++) {
    while (!(UCSR0A & _BV(UDRE0))) {
    }
    UDR0 = codes[i];
  }
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum >> 8;
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum;
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = finished;
  for (;;) {
  }
}
