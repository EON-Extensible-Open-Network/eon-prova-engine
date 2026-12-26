// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Counts pulses of a flow meter on T1 (pin 5) with timer 1 as a hardware
// counter, and measures the width of single pulses on pin 7.
void setup() {
  Serial.begin(115200);
  pinMode(5, INPUT);
  pinMode(7, INPUT);
  TCCR1A = 0;
  TCCR1B = _BV(CS12) | _BV(CS11) | _BV(CS10);  // external clock, rising edge
  TCNT1 = 0;
}

void loop() {
  static unsigned long last = 0;
  if (millis() - last >= 25) {
    last = millis();
    Serial.print(F("count "));
    Serial.println(TCNT1);
    unsigned long width = pulseIn(7, HIGH, 20000);
    Serial.print(F("width "));
    Serial.print(width);
    unsigned long gap = pulseInLong(7, LOW, 20000);
    Serial.print(F(" low "));
    Serial.println(gap);
  }
}
