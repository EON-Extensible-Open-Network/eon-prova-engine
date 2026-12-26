// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Two LEDs blinking at different rates without delay(), and a tick on serial.
const byte FAST_LED = 13;
const byte SLOW_LED = 12;
unsigned long lastFast = 0;
unsigned long lastSlow = 0;

void setup() {
  pinMode(FAST_LED, OUTPUT);
  pinMode(SLOW_LED, OUTPUT);
  Serial.begin(115200);
  Serial.println(F("blink"));
}

void loop() {
  unsigned long now = millis();
  if (now - lastFast >= 7) {
    lastFast = now;
    digitalWrite(FAST_LED, !digitalRead(FAST_LED));
  }
  if (now - lastSlow >= 31) {
    lastSlow = now;
    PINB = _BV(4);  // toggle pin 12
    Serial.print(F("t="));
    Serial.print(now);
    Serial.print(F(" us="));
    Serial.println(micros());
  }
  delayMicroseconds(150);
}
