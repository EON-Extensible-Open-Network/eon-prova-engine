// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage for what the ATmega328P does not have: EICALL, EIJMP, ELPM and the
// 22-bit program counter. Runs on the CPU of an ATmega2560; see mega.S.
extern "C" void mega_main(void) __attribute__((noreturn));

int main(void) { mega_main(); }
