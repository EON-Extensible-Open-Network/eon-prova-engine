// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// A potentiometer on A0 sets a hobby servo on pin 9. The pulses are made by
// timer 1: compare A ends the 20 ms frame, compare B ends the pulse.
const byte SERVO_PIN = 9;
volatile uint16_t pulse = 3000;  // ticks of 0.5 us

ISR(TIMER1_COMPA_vect) {
  PORTB |= _BV(1);
  OCR1B = pulse;
}

ISR(TIMER1_COMPB_vect) { PORTB &= ~_BV(1); }

void setup() {
  Serial.begin(115200);
  pinMode(SERVO_PIN, OUTPUT);
  noInterrupts();
  TCCR1A = 0;
  TCCR1B = _BV(WGM12) | _BV(CS11);  // CTC, clk/8
  OCR1A = 39999;
  OCR1B = pulse;
  TCNT1 = 39000;
  TIMSK1 = _BV(OCIE1A) | _BV(OCIE1B);
  interrupts();
}

void loop() {
  static int lastAngle = -1;
  int raw = analogRead(A0);
  int angle = map(raw, 0, 1023, 0, 180);
  uint16_t ticks = constrain(map(angle, 0, 180, 1088, 4800), 1088, 4800);
  noInterrupts();
  pulse = ticks;
  interrupts();
  if (angle != lastAngle) {
    lastAngle = angle;
    Serial.print(F("angle "));
    Serial.println(angle);
  }
  delay(4);
}
