// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// A battery node: sleeps until the watchdog wakes it, takes a reading, and
// restarts itself through the watchdog after a few rounds.
#include <avr/sleep.h>
#include <avr/wdt.h>

uint8_t boots __attribute__((section(".noinit")));
uint16_t magic __attribute__((section(".noinit")));
volatile byte woke = 0;

ISR(WDT_vect) { woke++; }

void watchdogInterrupt() {
  noInterrupts();
  wdt_reset();
  WDTCSR = _BV(WDCE) | _BV(WDE);
  WDTCSR = _BV(WDIE);  // interrupt only, 16 ms
  interrupts();
}

void setup() {
  byte cause = MCUSR;
  MCUSR = 0;
  wdt_disable();
  if (magic != 0x5EED) {
    magic = 0x5EED;
    boots = 0;
  }
  boots++;
  Serial.begin(115200);
  pinMode(LED_BUILTIN, OUTPUT);
  Serial.print(F("boot "));
  Serial.print(boots);
  Serial.print(F(" cause "));
  Serial.println(cause);
  Serial.flush();
  watchdogInterrupt();
}

void loop() {
  static byte rounds = 0;
  set_sleep_mode(SLEEP_MODE_PWR_DOWN);
  byte before = woke;
  sleep_enable();
  while (woke == before) sleep_cpu();
  sleep_disable();
  digitalWrite(LED_BUILTIN, rounds & 1);
  Serial.print(F("reading "));
  Serial.println(analogRead(A0));
  Serial.flush();
  if (++rounds == 3 && boots < 3) {
    wdt_enable(WDTO_15MS);  // ask to be restarted
    for (;;) {
    }
  }
}
