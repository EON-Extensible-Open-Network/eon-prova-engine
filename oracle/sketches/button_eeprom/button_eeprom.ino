// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Counts debounced presses, keeps the count in EEPROM, shows it on three LEDs.
// A second button clears it through an external interrupt.
#include <EEPROM.h>

const byte BUTTON = 4;
const byte CLEAR = 2;
const byte LEDS[] = {8, 9, 10};

struct Saved {
  uint16_t magic;
  uint16_t presses;
};

Saved saved;
bool stable = HIGH;
bool lastRaw = HIGH;
unsigned long changedAt = 0;
volatile bool clearRequested = false;

void requestClear() { clearRequested = true; }

void show() {
  for (byte i = 0; i < 3; i++) digitalWrite(LEDS[i], (saved.presses >> i) & 1);
  Serial.print(F("presses "));
  Serial.println(saved.presses);
}

void setup() {
  Serial.begin(115200);
  pinMode(BUTTON, INPUT_PULLUP);
  pinMode(CLEAR, INPUT_PULLUP);
  for (byte i = 0; i < 3; i++) pinMode(LEDS[i], OUTPUT);
  EEPROM.get(0, saved);
  if (saved.magic != 0xE0A1) {
    saved.magic = 0xE0A1;
    saved.presses = 0;
    EEPROM.put(0, saved);
  }
  attachInterrupt(digitalPinToInterrupt(CLEAR), requestClear, FALLING);
  show();
}

void loop() {
  bool raw = digitalRead(BUTTON);
  if (raw != lastRaw) {
    lastRaw = raw;
    changedAt = millis();
  }
  if (millis() - changedAt >= 3 && raw != stable) {
    stable = raw;
    if (stable == LOW) {
      saved.presses++;
      EEPROM.put(0, saved);
      show();
    }
  }
  if (clearRequested) {
    clearRequested = false;
    saved.presses = 0;
    EEPROM.put(0, saved);
    show();
  }
}
