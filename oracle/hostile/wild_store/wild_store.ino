// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Hostile: loads and stores beyond the RAM and below address 0, through every
// pointer and addressing form.
int main(void) {
  __asm__ volatile(
      "ldi r26, 0xfe\n ldi r27, 0xff\n"
      "ldi r28, 0xfe\n ldi r29, 0xff\n"
      "ldi r30, 0xfe\n ldi r31, 0xff\n"
      "1: st X+, r16\n"
      "st Y+, r17\n"
      "std Z+63, r18\n"
      "ldd r19, Y+63\n"
      "ld r20, -Z\n"
      "st -Y, r20\n"
      "sts 0xffff, r21\n"
      "lds r22, 0xfffe\n"
      "lpm r23, Z+\n"
      "rjmp 1b\n");
  for (;;) {
  }
}
