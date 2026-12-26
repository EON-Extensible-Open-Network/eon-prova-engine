// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Logs a temperature sensor (1.1 V reference), a light divider and the supply
// reading of an unused pin as CSV.
#include <avr/pgmspace.h>

const uint16_t LIGHT_TABLE[] PROGMEM = {1, 3, 8, 20, 45, 90, 180, 350, 700};
const char HEADER[] PROGMEM = "n,temp,light,vref";

uint16_t lux(int raw) {
  int slot = raw / 128;
  uint16_t low = pgm_read_word(&LIGHT_TABLE[slot]);
  uint16_t high = pgm_read_word(&LIGHT_TABLE[slot + 1]);
  return low + (uint32_t)(high - low) * (raw % 128) / 128;
}

float temperature() {
  analogReference(INTERNAL);
  analogRead(A1);  // the first reading after a reference change is thrown away
  long sum = 0;
  for (byte i = 0; i < 8; i++) sum += analogRead(A1);
  return sum / 8.0 * 1.1 / 1024.0 * 100.0;  // LM35: 10 mV per degree
}

void setup() {
  Serial.begin(57600);
  char header[24];
  strcpy_P(header, HEADER);
  Serial.println(header);
}

void loop() {
  static int n = 0;
  float t = temperature();
  analogReference(DEFAULT);
  analogRead(A2);
  int light = analogRead(A2);
  analogReference(EXTERNAL);
  int ext = analogRead(A3);
  char line[48];
  char temp[10];
  dtostrf(t, 0, 2, temp);
  snprintf_P(line, sizeof line, PSTR("%d,%s,%u,%d"), n++, temp, lux(light), ext);
  Serial.println(line);
  delay(5);
}
