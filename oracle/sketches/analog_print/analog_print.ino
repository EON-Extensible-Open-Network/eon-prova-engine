// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Prints what analogRead gives: A0 and A1 against the supply, A2 against the
// 1.1 V inside, every 10 ms.
void setup() { Serial.begin(115200); }

void loop() {
  analogReference(DEFAULT);
  Serial.print(analogRead(A0));
  Serial.print(' ');
  Serial.print(analogRead(A1));
  Serial.print(' ');
  analogReference(INTERNAL);
  Serial.println(analogRead(A2));
  delay(10);
}
