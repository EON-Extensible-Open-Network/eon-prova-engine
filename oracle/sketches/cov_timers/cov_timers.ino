// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: timers 0, 1 and 2 in every waveform mode, compare output mode and
// prescaler, with interrupts, forced compare and external clocks.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint8_t hits[9];
volatile uint16_t seen;

ISR(TIMER0_OVF_vect) { hits[0]++; }
ISR(TIMER0_COMPA_vect) { hits[1]++; }
ISR(TIMER0_COMPB_vect) { hits[2]++; }
ISR(TIMER1_OVF_vect) { hits[3]++; }
ISR(TIMER1_COMPA_vect) { hits[4]++; }
ISR(TIMER1_COMPB_vect) { hits[5]++; }
ISR(TIMER2_OVF_vect) { hits[6]++; }
ISR(TIMER2_COMPA_vect) { hits[7]++; }
ISR(TIMER2_COMPB_vect) { hits[8]++; }
ISR(TIMER1_CAPT_vect) {}  // never fires: avr8js has no input capture

static void spin(uint16_t n) {
  while (n--) __asm__ volatile("nop");
}

static void quiet() {
  TCCR0B = 0;
  TCCR1B = 0;
  TCCR2B = 0;
  TCCR0A = 0;
  TCCR1A = 0;
  TCCR2A = 0;
  TIMSK0 = 0;
  TIMSK1 = 0;
  TIMSK2 = 0;
  TIFR0 = 7;
  TIFR1 = 0x27;
  TIFR2 = 7;
}

// timers 0 and 2 have the same shape
static void eightBit(volatile uint8_t &tccra, volatile uint8_t &tccrb, volatile uint8_t &ocra,
                     volatile uint8_t &ocrb, volatile uint8_t &tcnt, volatile uint8_t &timsk,
                     volatile uint8_t &tifr) {
  static const uint8_t MODES[] = {0, 1, 2, 3, 5, 7};
  for (uint8_t m = 0; m < sizeof MODES; m++) {
    for (uint8_t com = 0; com < 4; com++) {
      uint8_t mode = MODES[m];
      tccrb = 0;
      tccra = 0;
      tcnt = 0;
      ocra = 239;
      ocrb = 60;
      tifr = 7;
      timsk = 7;
      tccra = com << 6 | com << 4 | (mode & 3);
      tccrb = (mode & 4) << 1 | 1;  // clk/1
      spin(150);
      seen += tcnt;
      ocra = 179;  // buffered in the PWM modes
      ocrb = 30;
      spin(120);
      tcnt = 250;  // across the top
      spin(20);
      seen += tcnt;
      ocrb = 0;  // the edges of the range
      spin(100);
      ocrb = 255;
      spin(100);
      tifr = 7;
      tccrb |= 0xC0;  // force output compare, ignored in the PWM modes
      spin(30);
      seen += tifr;
      timsk = 0;
      tccrb = 0;
      tccra = 0;
    }
  }
}

static void sixteenBit() {
  for (uint8_t mode = 0; mode < 16; mode++) {
    for (uint8_t com = 0; com < 4; com++) {
      TCCR1B = 0;
      TCCR1A = 0;
      TCNT1 = 0;
      ICR1 = 299;
      OCR1A = 199;
      OCR1B = 50;
      TIFR1 = 0x27;
      TIMSK1 = 0x07;
      TCCR1A = com << 6 | com << 4 | (mode & 3);
      TCCR1B = (mode >> 2) << 3 | 1;
      spin(200);
      seen += TCNT1;
      OCR1A = 250;
      OCR1B = 100;
      spin(150);
      // near the end of the fixed tops
      uint16_t top = mode == 1 || mode == 5 ? 0xFF : mode == 2 || mode == 6 ? 0x1FF
                     : mode == 3 || mode == 7 ? 0x3FF : mode == 0 || mode == 13 ? 0xFFFF : 0;
      if (top) TCNT1 = top - 20;
      spin(60);
      seen += TCNT1;
      TCCR1C = _BV(FOC1A) | _BV(FOC1B);
      spin(20);
      seen += TIFR1;
      TIMSK1 = 0;
      TCCR1B = 0;
      TCCR1A = 0;
    }
  }
}

static void prescalers() {
  quiet();
  // CTC with toggle outputs, so each tick rate shows on the pins. At the fast
  // rates the top is high enough for the interrupts to leave time over.
  for (uint8_t cs = 1; cs <= 5; cs++) {
    TCCR0A = _BV(WGM01) | _BV(COM0A0);
    OCR0A = cs < 3 ? 99 : 3;
    TCNT0 = 0;
    TIMSK0 = _BV(OCIE0A);
    TCCR0B = cs;
    OCR1A = cs < 3 ? 99 : 2;
    TCNT1 = 0;
    TCCR1A = _BV(COM1A0);
    TCCR1B = _BV(WGM12) | cs;
    for (uint16_t i = 0; i < (cs < 4 ? 60 : 900); i++) seen += TCNT0 + TCNT1;
    TCCR0B = 0;
    TCCR1B = 0;
  }
  for (uint8_t cs = 1; cs <= 7; cs++) {
    TCCR2A = _BV(WGM21) | _BV(COM2A0);
    OCR2A = cs < 3 ? 99 : 3;
    TCNT2 = 0;
    TIMSK2 = _BV(OCIE2A);
    TCCR2B = cs;
    for (uint16_t i = 0; i < (cs < 4 ? 60 : 700); i++) seen += TCNT2;
    TCCR2B = 0;
  }
  quiet();
}

// Timers 0 and 1 counting edges on their T0 (PD4) and T1 (PD5) pins. No compare
// output of port D is connected meanwhile (avr8js deviation D6).
static void externalClocks() {
  quiet();
  TIMSK0 = 7;
  TIMSK1 = 7;
  // edges from outside
  for (uint8_t cs = 6; cs <= 7; cs++) {
    TCNT0 = 252;
    TCNT1 = 0xFFFC;
    OCR0A = 3;
    OCR1A = 5;
    TCCR0B = cs;
    TCCR1B = cs;
    for (uint16_t i = 0; i < 2500; i++) seen += TCNT0 + TCNT1;
    TCCR0B = 0;
    TCCR1B = 0;
  }
  // edges made by the program on its own pins
  DDRD |= _BV(4) | _BV(5);
  TCNT0 = 0;
  TCNT1 = 0;
  TCCR0B = 7;
  TCCR1B = 6;
  for (uint8_t i = 0; i < 40; i++) {
    PIND = _BV(4) | _BV(5);
    seen += TCNT0 + TCNT1;
  }
  TCCR0B = 0;
  TCCR1B = 0;
  // timer 1 counting the output of timer 0 (OC0B is PD5 = T1)
  TCNT0 = 0;
  TCNT1 = 0;
  OCR0A = 99;
  OCR0B = 50;
  TCCR1B = 7;
  TCCR0A = _BV(WGM01) | _BV(COM0B0);
  TCCR0B = 1;
  for (uint16_t i = 0; i < 300; i++) seen += TCNT1;
  quiet();
  DDRD &= ~(_BV(4) | _BV(5));
}

int main(void) {
  DDRB = _BV(1) | _BV(2) | _BV(3);
  DDRD = _BV(3) | _BV(5) | _BV(6);
  UCSR0B = _BV(TXEN0);
  sei();
  eightBit(TCCR0A, TCCR0B, OCR0A, OCR0B, TCNT0, TIMSK0, TIFR0);
  eightBit(TCCR2A, TCCR2B, OCR2A, OCR2B, TCNT2, TIMSK2, TIFR2);
  sixteenBit();
  DDRD = _BV(3) | _BV(6);
  prescalers();
  externalClocks();
  // synchronisation and asynchronous registers are plain bytes in avr8js
  GTCCR = _BV(TSM) | _BV(PSRSYNC);
  GTCCR = 0;
  ASSR = 0;
  for (uint8_t i = 0; i < sizeof hits; i++) {
    while (!(UCSR0A & _BV(UDRE0))) {
    }
    UDR0 = hits[i];
  }
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = '.';
  for (;;) {
  }
}
