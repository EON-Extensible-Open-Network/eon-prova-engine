// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The tests of avr8js 0.21.1, one for each, file for file, under their original names.

#![allow(clippy::panic, reason = "tests, and their helpers")]
#![allow(clippy::doc_markdown, reason = "the names are those of the original")]

mod adc;
mod clock;
mod cpu;
mod eeprom;
mod gpio;
mod instruction;
mod interrupt;
mod spec_count;
mod spi;
mod support;
mod timer;
mod timer_attiny;
mod twi;
mod usart;
mod watchdog;
