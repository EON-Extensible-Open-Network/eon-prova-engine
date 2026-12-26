// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Fades LEDs on all six PWM pins, each a sixth of a cycle apart.
const byte PINS[] = {3, 5, 6, 9, 10, 11};
const byte LEVELS[] = {0, 1, 40, 128, 200, 254, 255, 100, 20};

void setup() {
  Serial.begin(115200);
  for (byte i = 0; i < 6; i++) pinMode(PINS[i], OUTPUT);
}

void loop() {
  static unsigned step = 0;
  unsigned long start = micros();
  for (byte i = 0; i < 6; i++) analogWrite(PINS[i], LEVELS[(step + i) % sizeof LEVELS]);
  delay(5);
  unsigned long took = micros() - start;
  if (step % 8 == 0) {
    Serial.print(step);
    Serial.print(' ');
    Serial.print(took);
    Serial.print(' ');
    Serial.println(millis());
  }
  step++;
}
