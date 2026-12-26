// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: every ADC input and reference, both alignments, every prescaler,
// polled and by interrupt.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint8_t done = 0;
volatile uint16_t sum;
uint16_t readings[16];

static void mix(uint16_t v) { sum = sum * 31 + v; }

ISR(ADC_vect) {
  mix(ADC);
  if (++done < 12) {
    ADMUX = _BV(REFS0) | (done & 7);
    ADCSRA |= _BV(ADSC);
  }
}

static uint16_t convert(uint8_t admux) {
  ADMUX = admux;
  ADCSRA |= _BV(ADSC);
  while (ADCSRA & _BV(ADSC)) {
  }
  uint8_t low = ADCL;
  uint8_t high = ADCH;
  return low | high << 8;
}

int main(void) {
  // a conversion with the converter off reads zero
  ADMUX = _BV(REFS0);
  ADCSRA = _BV(ADSC);
  while (ADCSRA & _BV(ADSC)) {
  }
  mix(ADC);
  ADCSRA = _BV(ADEN) | 4;
  for (uint8_t ref = 0; ref < 4; ref++) {
    for (uint8_t left = 0; left < 2; left++) {
      for (uint8_t channel = 0; channel < 16; channel++) {
        readings[channel] = convert(ref << 6 | left << ADLAR | channel);
        mix(readings[channel]);
      }
    }
  }
  for (uint8_t prescaler = 0; prescaler < 8; prescaler++) {
    ADCSRA = _BV(ADEN) | prescaler;
    mix(convert(_BV(REFS0) | 2));
    ADCSRA |= _BV(ADIF);
  }
  // a second start while converting is ignored; auto trigger does nothing
  ADCSRA = _BV(ADEN) | 7;
  ADCSRB = 3;
  ADCSRA |= _BV(ADATE) | _BV(ADSC);
  ADCSRA |= _BV(ADSC);
  while (ADCSRA & _BV(ADSC)) {
  }
  mix(ADCW);
  DIDR0 = 0x3F;
  // by interrupt
  ADCSRB = 0;
  sei();
  ADMUX = _BV(REFS0);
  ADCSRA = _BV(ADEN) | _BV(ADIE) | _BV(ADSC) | 3;
  while (done < 12) {
  }
  UCSR0B = _BV(TXEN0);
  for (uint8_t i = 0; i < 8; i++) {
    while (!(UCSR0A & _BV(UDRE0))) {
    }
    UDR0 = readings[i] >> 8;
  }
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum >> 8;
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = sum;
  for (;;) {
  }
}
