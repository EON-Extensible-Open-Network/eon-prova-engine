// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: the USART with every frame format, polled and by interrupt.
#include <avr/interrupt.h>
#include <avr/io.h>

volatile uint8_t got[24];
volatile uint8_t received = 0;
volatile uint8_t emptied = 0;
volatile uint8_t completed = 0;
const char *volatile out;
volatile uint16_t sum;

ISR(USART_RX_vect) {
  uint8_t status = UCSR0A;
  uint8_t ninth = UCSR0B & _BV(RXB80);
  uint8_t byte = UDR0;
  if (received < sizeof got) got[received] = byte ^ (status & 0x1C) ^ ninth;
  received++;
}

ISR(USART_UDRE_vect) {
  if (*out) {
    UDR0 = *out++;
  } else {
    UCSR0B &= ~_BV(UDRIE0);
  }
  emptied++;
}

ISR(USART_TX_vect) { completed++; }

static void spin(uint16_t n) {
  while (n--) __asm__ volatile("nop");
}

static void put(uint8_t c) {
  while (!(UCSR0A & _BV(UDRE0))) sum++;
  UDR0 = c;
}

static void listen(uint8_t until) {
  uint16_t patience = 0;
  while (received < until && ++patience) {
  }
}

int main(void) {
  sei();
  // receive: by interrupt, 8N1
  UBRR0 = 1;
  UCSR0C = _BV(UCSZ01) | _BV(UCSZ00);
  UCSR0B = _BV(RXEN0) | _BV(RXCIE0);
  listen(6);
  // receive by polling, five data bits
  UCSR0B = _BV(RXEN0);
  UCSR0C = 0;
  for (uint8_t i = 0; i < 3; i++) {
    uint16_t patience = 0;
    while (!(UCSR0A & _BV(RXC0)) && ++patience) {
    }
    sum = sum * 31 + UCSR0A + UDR0;
  }
  // a byte that is never read is overwritten by the next
  spin(3000);
  sum = sum * 31 + UDR0;
  // receiver off: nothing arrives
  UCSR0B = 0;
  spin(3000);
  sum = sum * 31 + UCSR0A;

  // transmit: every frame format
  UCSR0B = _BV(TXEN0);
  static const uint8_t SIZES[] = {0, 1, 2, 3, 7};  // 5, 6, 7, 8, 9 bits
  for (uint8_t s = 0; s < sizeof SIZES; s++) {
    for (uint8_t parity = 0; parity < 4; parity++) {
      for (uint8_t stop = 0; stop < 2; stop++) {
        uint8_t n = SIZES[s];
        // Set up with the transmitter off: in avr8js a write to UCSR0A clears
        // the stored UDRE0, and enabling the transmitter sets it again.
        UCSR0B = 0;
        UCSR0A = (parity & 1) ? _BV(U2X0) : 0;
        UCSR0C = parity << 4 | stop << 3 | (n & 3) << 1;
        UBRR0 = 1 + stop;
        UCSR0B = _BV(TXEN0) | (n & 4) | ((s ^ stop) & 1);  // TXB8
        put(0xA5);
        put(s * 16 + parity * 2 + stop);
        while (!(UCSR0A & _BV(TXC0))) sum++;
        UCSR0A = UCSR0A | _BV(TXC0);
      }
    }
  }
  // transmit by interrupt
  UCSR0C = _BV(UCSZ01) | _BV(UCSZ00);
  UCSR0B = 0;
  UCSR0A = _BV(U2X0);
  UBRR0H = 0;
  UBRR0L = 3;
  out = "interrupts";
  // two writes: avr8js does not raise "data register empty" when one write
  // sets TXEN0 and UDRIE0 together
  UCSR0B = _BV(TXEN0);
  UCSR0B = _BV(TXEN0) | _BV(UDRIE0) | _BV(TXCIE0);
  while (UCSR0B & _BV(UDRIE0)) {
  }
  spin(2000);
  // the multi-processor bit and a large divisor
  UCSR0B = 0;
  UCSR0A = _BV(MPCM0);
  UBRR0 = 0x0103;
  UCSR0B = _BV(TXEN0);
  put(emptied);
  put(completed);
  put(sum >> 8);
  put(sum);
  for (uint8_t i = 0; i < 6; i++) put(got[i]);
  // enabling the transmitter again marks the buffer empty
  out = "bye";
  UCSR0B = 0;
  UCSR0B = _BV(TXEN0);
  UCSR0B = _BV(TXEN0) | _BV(UDRIE0);
  while (UCSR0B & _BV(UDRIE0)) {
  }
  for (;;) {
  }
}
