// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Scans the I2C bus, then talks to two register devices: a sensor at 0x48 and
// a small memory at 0x50 whose upper part cannot be written.
#include <Wire.h>

void scan() {
  for (byte address = 0x46; address <= 0x52; address++) {
    Wire.beginTransmission(address);
    byte result = Wire.endTransmission();
    if (result == 0) {
      Serial.print(F("found 0x"));
      Serial.println(address, HEX);
    }
  }
}

int readTemperature() {
  Wire.beginTransmission(0x48);
  Wire.write((byte)0x00);
  Wire.endTransmission(false);  // repeated start
  if (Wire.requestFrom(0x48, 2) != 2) return -999;
  int high = Wire.read();
  int low = Wire.read();
  return (high << 8 | low) >> 4;
}

byte writeMemory(byte at, const char *text) {
  Wire.beginTransmission(0x50);
  Wire.write(at);
  Wire.write(text);
  return Wire.endTransmission();
}

void setup() {
  Serial.begin(115200);
  Wire.begin();
  Wire.setClock(400000);
  scan();
}

void loop() {
  static byte round = 0;
  Serial.print(F("temp "));
  Serial.println(readTemperature());
  byte at = 2 + round * 9;
  Serial.print(F("write at "));
  Serial.print(at);
  Serial.print(F(" -> "));
  Serial.println(writeMemory(at, "prova!"));
  Wire.beginTransmission(0x50);
  Wire.write(at);
  Wire.endTransmission();
  Wire.requestFrom(0x50, 8);
  while (Wire.available()) Serial.write(Wire.read());
  Serial.println();
  Serial.print(F("nobody "));
  Serial.println(Wire.requestFrom(0x22, 3));
  round++;
  delay(10);
}
