// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: the clock prescaler, and the watchdog as interrupt, as interrupt
// then reset, and as reset. The watchdog period is measured with timer 1.
#include <avr/interrupt.h>
#include <avr/io.h>
#include <avr/wdt.h>

uint8_t phase __attribute__((section(".noinit")));
uint16_t magic __attribute__((section(".noinit")));
uint16_t periods[20] __attribute__((section(".noinit")));
volatile uint8_t fired = 0;

ISR(WDT_vect) { fired++; }

static void put(uint8_t c) {
  while (!(UCSR0A & _BV(UDRE0))) {
  }
  UDR0 = c;
}

static void prescale(uint8_t value) {
  uint8_t sreg = SREG;
  cli();
  CLKPR = _BV(CLKPCE);
  CLKPR = value;
  SREG = sreg;
}

static void watchdog(uint8_t value) {
  uint8_t sreg = SREG;
  cli();
  wdt_reset();
  WDTCSR = _BV(WDCE) | _BV(WDE);
  WDTCSR = value;
  SREG = sreg;
}

static uint16_t ticksUntilFired() {
  uint8_t before = fired;
  TCCR1B = 0;
  TCNT1 = 0;
  wdt_reset();
  TCCR1B = _BV(CS11);  // clk/8
  while (fired == before) {
  }
  return TCNT1;
}

int main(void) {
  uint8_t cause = MCUSR;
  MCUSR = 0;
  wdt_disable();
  if (magic != 0xC0DE) {
    magic = 0xC0DE;
    phase = 0;
  }
  UCSR0B = _BV(TXEN0);
  put('0' + phase);
  put(cause);
  sei();

  if (phase == 0) {
    phase = 1;
    // every prescaler value, the reserved ones too; 16 ms at 16 MHz / 2^n
    for (uint8_t n = 0; n < 16; n++) {
      prescale(n);
      periods[n] = CLKPR;
      if (n >= 4 && n != 9 && n != 10) {
        watchdog(_BV(WDIE));
        periods[n] = ticksUntilFired();
        watchdog(0);
      }
    }
    // writes that must be ignored: no unlock, and too late after it
    prescale(2);
    CLKPR = 5;
    CLKPR = _BV(CLKPCE);
    __asm__ volatile("nop\n nop\n nop\n nop\n nop\n nop");
    CLKPR = 6;
    put(CLKPR);
    // the watchdog ignores a change without the unlock sequence
    prescale(8);
    watchdog(_BV(WDIE));
    WDTCSR = _BV(WDIE) | _BV(WDE) | _BV(WDP2);
    put(WDTCSR);
    // longer timeouts
    watchdog(_BV(WDIE) | _BV(WDP0));
    periods[16] = ticksUntilFired();
    watchdog(_BV(WDIE) | _BV(WDP2) | _BV(WDP1));
    periods[17] = ticksUntilFired();
    watchdog(_BV(WDIE) | _BV(WDP3));
    periods[18] = ticksUntilFired();
    for (uint8_t i = 0; i < 19; i++) put(periods[i] ^ (periods[i] >> 8));
    // interrupt first, reset on the next time-out
    prescale(6);
    watchdog(_BV(WDIE) | _BV(WDE));
    for (;;) {
    }
  }
  if (phase == 1) {
    phase = 2;
    prescale(6);
    watchdog(_BV(WDE));
    // as long as it is fed, nothing happens
    for (uint16_t i = 0; i < 3000; i++) {
      wdt_reset();
      __asm__ volatile("nop\n nop\n nop\n nop");
    }
    put('f');
    for (;;) {
    }
  }
  put('.');
  for (;;) {
  }
}
