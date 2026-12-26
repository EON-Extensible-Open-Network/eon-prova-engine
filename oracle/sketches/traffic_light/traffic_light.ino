// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// A pedestrian crossing: cars have green until a button is pressed, then the
// walk light comes on with a buzzer.
const byte RED = 10, AMBER = 9, GREEN = 8, WALK = 7, BUZZER = 6;
const byte BUTTON = 2, NIGHT = 3;

enum State { CARS, STOPPING, WALKING, CLEARING };
State state = CARS;
unsigned long since = 0;
volatile bool wanted = false;
volatile byte nightEdges = 0;

void press() { wanted = true; }
void nightSwitch() { nightEdges++; }

void enter(State next) {
  state = next;
  since = millis();
  digitalWrite(GREEN, next == CARS);
  digitalWrite(AMBER, next == STOPPING);
  digitalWrite(RED, next == WALKING || next == CLEARING);
  digitalWrite(WALK, next == WALKING);
  if (next == WALKING) tone(BUZZER, 2000);
  else noTone(BUZZER);
  Serial.print(F("state "));
  Serial.println((int)next);
}

void setup() {
  Serial.begin(115200);
  for (byte pin = BUZZER; pin <= RED; pin++) pinMode(pin, OUTPUT);
  pinMode(BUTTON, INPUT_PULLUP);
  pinMode(NIGHT, INPUT_PULLUP);
  attachInterrupt(digitalPinToInterrupt(BUTTON), press, FALLING);
  attachInterrupt(digitalPinToInterrupt(NIGHT), nightSwitch, CHANGE);
  enter(CARS);
}

void loop() {
  unsigned long in = millis() - since;
  switch (state) {
    case CARS:
      if (wanted && in > 20) {
        wanted = false;
        enter(STOPPING);
      }
      break;
    case STOPPING:
      if (in > 15) enter(WALKING);
      break;
    case WALKING:
      if (in > 30) enter(CLEARING);
      break;
    case CLEARING:
      digitalWrite(WALK, (in / 4) & 1);
      if (in > 20) enter(CARS);
      break;
  }
  if (nightEdges & 1) digitalWrite(AMBER, (millis() / 8) & 1);
}
