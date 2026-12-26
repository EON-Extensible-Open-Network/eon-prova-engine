// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! avr8js 0.21.1 has 264 tests besides those of its assembler. Every spec file here has as many tests as
//! the original, less those that its head names and gives a reason for.

/// Spec file, its port, tests in the original, tests without a counterpart.
const SPECS: [(&str, &str, usize, usize); 13] = [
    ("cpu/cpu", include_str!("cpu.rs"), 6, 0),
    ("cpu/instruction", include_str!("instruction.rs"), 97, 0),
    ("cpu/interrupt", include_str!("interrupt.rs"), 2, 0),
    ("peripherals/gpio", include_str!("gpio.rs"), 22, 1),
    ("peripherals/timer", include_str!("timer.rs"), 55, 0),
    ("peripherals/usart", include_str!("usart.rs"), 28, 0),
    ("peripherals/spi", include_str!("spi.rs"), 11, 0),
    ("peripherals/twi", include_str!("twi.rs"), 7, 0),
    ("peripherals/adc", include_str!("adc.rs"), 2, 0),
    ("peripherals/eeprom", include_str!("eeprom.rs"), 10, 0),
    ("peripherals/watchdog", include_str!("watchdog.rs"), 6, 0),
    ("peripherals/clock", include_str!("clock.rs"), 8, 0),
    (
        "peripherals/timer-attiny",
        include_str!("timer_attiny.rs"),
        10,
        0,
    ),
];

#[test]
fn every_test_of_the_original_is_ported() {
    for (spec, port, original, without) in SPECS {
        let tests = port.lines().filter(|line| *line == "#[test]").count();
        assert_eq!(tests + without, original, "{spec}.spec.ts");
    }
    let total: usize = SPECS.iter().map(|(_, _, original, _)| original).sum();
    assert_eq!(
        total, 264,
        "tests in the original over all rows must sum to 264; a row is missing or doubled"
    );
}
