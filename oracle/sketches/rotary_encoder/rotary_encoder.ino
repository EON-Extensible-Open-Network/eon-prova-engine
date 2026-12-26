// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// A rotary encoder on pins 4 and 5, its push button on A0 and a limit switch
// on 8, all read through pin-change interrupts on the three ports.
volatile int position = 0;
volatile byte pushes = 0;
volatile byte limits = 0;
volatile byte lastAB = 3;

ISR(PCINT2_vect) {
  static const int8_t STEP[16] = {0, -1, 1, 0, 1, 0, 0, -1, -1, 0, 0, 1, 0, 1, -1, 0};
  byte ab = (PIND >> 4) & 3;
  position += STEP[(lastAB << 2) | ab];
  lastAB = ab;
}

ISR(PCINT1_vect) {
  if (!(PINC & _BV(0))) pushes++;
}

ISR(PCINT0_vect) { limits++; }

void setup() {
  Serial.begin(115200);
  pinMode(4, INPUT_PULLUP);
  pinMode(5, INPUT_PULLUP);
  pinMode(A0, INPUT_PULLUP);
  pinMode(8, INPUT_PULLUP);
  PCMSK2 = _BV(PCINT20) | _BV(PCINT21);
  PCMSK1 = _BV(PCINT8);
  PCMSK0 = _BV(PCINT0);
  PCIFR = _BV(PCIF0) | _BV(PCIF1) | _BV(PCIF2);
  PCICR = _BV(PCIE0) | _BV(PCIE1) | _BV(PCIE2);
}

void loop() {
  static int shown = 0x7fff;
  noInterrupts();
  int now = position;
  interrupts();
  if (now != shown) {
    shown = now;
    Serial.print(now);
    Serial.print(' ');
    Serial.print(pushes);
    Serial.print(' ');
    Serial.println(limits);
  }
}
