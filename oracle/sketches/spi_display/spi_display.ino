// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Drives an SPI display (chip select 10, data/command 9) and reads an ID back
// from a second device in another SPI mode.
#include <SPI.h>
#include <avr/pgmspace.h>

const byte CS = 10;
const byte DC = 9;
const byte CS2 = 8;
const byte INIT[] PROGMEM = {0x01, 0x11, 0x3A, 0x05, 0x36, 0xC8, 0x29};

void command(byte c) {
  digitalWrite(DC, LOW);
  SPI.transfer(c);
  digitalWrite(DC, HIGH);
}

void setup() {
  Serial.begin(115200);
  pinMode(CS, OUTPUT);
  pinMode(DC, OUTPUT);
  pinMode(CS2, OUTPUT);
  digitalWrite(CS, HIGH);
  digitalWrite(CS2, HIGH);
  SPI.begin();
  SPI.beginTransaction(SPISettings(8000000, MSBFIRST, SPI_MODE0));
  digitalWrite(CS, LOW);
  for (byte i = 0; i < sizeof INIT; i++) command(pgm_read_byte(&INIT[i]));
  digitalWrite(CS, HIGH);
  SPI.endTransaction();
}

void loop() {
  static byte frame = 0;
  byte pixels[32];
  for (byte i = 0; i < sizeof pixels; i++) pixels[i] = i * frame + 3;

  SPI.beginTransaction(SPISettings(4000000, MSBFIRST, SPI_MODE0));
  digitalWrite(CS, LOW);
  command(0x2C);
  for (byte i = 0; i < 16; i++) SPI.transfer16(0xF800 >> (i & 7));
  SPI.transfer(pixels, sizeof pixels);  // the buffer receives what came back
  digitalWrite(CS, HIGH);
  SPI.endTransaction();

  SPI.beginTransaction(SPISettings(250000, LSBFIRST, SPI_MODE3));
  digitalWrite(CS2, LOW);
  SPI.transfer(0x9F);
  byte id = SPI.transfer(0x00);
  digitalWrite(CS2, HIGH);
  SPI.endTransaction();

  unsigned sum = 0;
  for (byte i = 0; i < sizeof pixels; i++) sum += pixels[i];
  Serial.print(F("frame "));
  Serial.print(frame++);
  Serial.print(F(" id "));
  Serial.print(id);
  Serial.print(F(" sum "));
  Serial.println(sum);
  delay(3);
}
