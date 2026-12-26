// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: INT0 and INT1 in every sense mode, pin changes on all three ports,
// edges from outside and from the program's own outputs, nesting and pull-ups.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint8_t count[5];
volatile uint8_t depth = 0;
volatile uint8_t deepest = 0;
volatile uint8_t nest = 0;
volatile uint16_t sum;

static void mix(uint8_t v) { sum = sum * 31 + v; }

static void spin(uint16_t n) {
  while (n--) __asm__ volatile("nop");
}

static void enter(uint8_t which) {
  count[which]++;
  if (++depth > deepest) deepest = depth;
  if (nest) {
    sei();
    spin(40);
    cli();
  }
  mix(PINB ^ PINC ^ PIND);
  depth--;
}

ISR(INT0_vect) {
  enter(0);
  // a low level keeps asking: stop after a few
  if ((EICRA & 3) == 0 && (count[0] & 7) == 0) EIMSK &= ~_BV(INT0);
}

ISR(INT1_vect) {
  enter(1);
  if ((EICRA & 0x0C) == 0 && (count[1] & 7) == 0) EIMSK &= ~_BV(INT1);
}

ISR(PCINT0_vect) { enter(2); }
ISR(PCINT1_vect) { enter(3); }
ISR(PCINT2_vect) { enter(4); }
ISR(TIMER0_OVF_vect, ISR_NOBLOCK) { mix(TCNT0); }

static void wait(uint16_t rounds) {
  for (uint16_t i = 0; i < rounds; i++) {
    mix(PINB);
    mix(PIND);
    spin(20);
  }
}

int main(void) {
  // pull-ups on every input the stimulus drives; PINx shows the outside level
  PORTD = _BV(2) | _BV(3) | _BV(7);
  PORTC = _BV(1);
  PORTB = _BV(4);
  mix(PINB);
  mix(PINC);
  mix(PIND);
  MCUCR = _BV(PUD);
  MCUCR = 0;
  sei();

  // each sense mode, edges from outside
  for (uint8_t mode = 0; mode < 4; mode++) {
    EIMSK = 0;
    EICRA = mode | mode << 2;
    EIFR = 3;
    EIMSK = _BV(INT0) | _BV(INT1);
    wait(500);
  }
  // a flag raised while the interrupt is off, then cleared or taken
  EIMSK = 0;
  EICRA = 0x0A;  // falling edge
  wait(150);
  mix(EIFR);
  EIFR = 3;
  mix(EIFR);

  // pin changes on the three ports
  PCMSK0 = _BV(PCINT4);
  PCMSK1 = _BV(PCINT9);
  PCMSK2 = _BV(PCINT23);
  PCIFR = 7;
  PCICR = 7;
  wait(800);
  PCMSK2 = 0;
  wait(200);
  PCMSK2 = _BV(PCINT23);
  PCICR = 0;
  wait(200);
  mix(PCIFR);
  PCIFR = 7;

  // nesting: every handler opens the door again, and timer 0 joins
  nest = 1;
  TIMSK0 = _BV(TOIE0);
  TCCR0B = 2;
  EICRA = 0x05;  // any change
  EIMSK = _BV(INT0) | _BV(INT1);
  PCICR = 7;
  wait(1500);
  nest = 0;
  TCCR0B = 0;

  // the program's own outputs raise the same interrupts
  PCICR = 0;
  EIMSK = 0;
  DDRD = _BV(2) | _BV(3) | _BV(7);
  DDRC = _BV(1);
  DDRB = _BV(4);
  EIFR = 3;
  PCIFR = 7;
  EIMSK = _BV(INT0) | _BV(INT1);
  PCICR = 7;
  for (uint8_t i = 0; i < 24; i++) {
    PIND = i & 1 ? _BV(2) : _BV(3);
    PORTD ^= _BV(7);
    PINC = _BV(1);
    if (i & 2) PINB = _BV(4);
    mix(count[0] + count[1] + count[2] + count[3] + count[4]);
  }
  // low level from an output
  EIMSK = 0;
  EICRA = 0;
  PORTD &= ~(_BV(2) | _BV(3));
  EIMSK = _BV(INT0) | _BV(INT1);
  spin(2000);

  UCSR0B = _BV(TXEN0);
  for (uint8_t i = 0; i < 5; i++) {
    while (!(UCSR0A & _BV(UDRE0))) {
    }
    UDR0 = count[i];
  }
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = deepest;
  for (;;) {
  }
}
