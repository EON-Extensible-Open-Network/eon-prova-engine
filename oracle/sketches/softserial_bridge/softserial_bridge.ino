// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Bridges a second serial port on pins 10 (in) and 11 (out) to the USB serial.
#include <SoftwareSerial.h>

SoftwareSerial module(10, 11);

void setup() {
  Serial.begin(115200);
  module.begin(19200);
  module.print(F("AT\r\n"));
  Serial.println(F("bridge"));
}

void loop() {
  if (module.available()) {
    int c = module.read();
    Serial.write(c);
    if (c == '\n') module.println(F("OK"));
  }
  if (Serial.available()) module.write(Serial.read());
}
