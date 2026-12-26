// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Plays a short tune on pin 8 with tone(); the LED follows the notes.
#include <avr/pgmspace.h>

struct Note {
  uint16_t pitch;
  uint8_t length;
};

const Note TUNE[] PROGMEM = {
    {523, 8}, {587, 8}, {659, 8}, {0, 4}, {784, 12}, {1047, 6}, {2093, 6}, {4186, 6}, {62, 20}};

void setup() {
  Serial.begin(115200);
  pinMode(LED_BUILTIN, OUTPUT);
  for (byte i = 0; i < sizeof TUNE / sizeof TUNE[0]; i++) {
    Note note;
    memcpy_P(&note, &TUNE[i], sizeof note);
    digitalWrite(LED_BUILTIN, note.pitch > 0);
    if (note.pitch) tone(8, note.pitch, note.length);
    delay(note.length + 2);
    Serial.println(note.pitch);
  }
  tone(8, 440);
  delay(15);
  noTone(8);
  tone(11, 31250);  // another pin once the first is free
  delay(2);
  noTone(11);
}

void loop() {}
