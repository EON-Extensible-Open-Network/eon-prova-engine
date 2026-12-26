// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// A small command console: "led on", "led off", "add 12 30", "rand", "pi",
// anything else is echoed back in capitals.
String line;
long commands = 0;

void reply(const String &text) {
  Serial.print(commands);
  Serial.print(F(": "));
  Serial.println(text);
}

void run(String text) {
  text.trim();
  commands++;
  if (text == "led on") {
    digitalWrite(LED_BUILTIN, HIGH);
    reply(F("led is on"));
  } else if (text == "led off") {
    digitalWrite(LED_BUILTIN, LOW);
    reply(F("led is off"));
  } else if (text.startsWith("add ")) {
    int space = text.indexOf(' ', 4);
    long a = text.substring(4, space).toInt();
    long b = text.substring(space + 1).toInt();
    reply(String(a) + " + " + String(b) + " = " + String(a + b));
    reply("hex " + String(a * b, HEX) + " bin " + String(a, BIN));
  } else if (text == "rand") {
    randomSeed(1234 + commands);
    String numbers;
    for (int i = 0; i < 4; i++) numbers += String(random(-50, 1000)) + " ";
    reply(numbers);
  } else if (text == "pi") {
    float x = 0;
    for (int k = 0; k < 40; k++) x += (k & 1 ? -4.0 : 4.0) / (2 * k + 1);
    char out[16];
    dtostrf(x, 9, 5, out);
    reply(String(out) + " sqrt " + String(sqrt(x), 4) + " sin " + String(sin(x / 6), 3));
  } else {
    text.toUpperCase();
    reply(text);
  }
}

void setup() {
  pinMode(LED_BUILTIN, OUTPUT);
  Serial.begin(115200);
  line.reserve(48);
  Serial.println(F("ready"));
}

void loop() {
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\n') {
      run(line);
      line = "";
    } else if (line.length() < 40) {
      line += c;
    }
  }
}
