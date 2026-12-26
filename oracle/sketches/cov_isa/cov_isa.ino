// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Coverage: every instruction. The work is in isa.S.
extern "C" void isa_main(void) __attribute__((noreturn));

int main(void) { isa_main(); }
