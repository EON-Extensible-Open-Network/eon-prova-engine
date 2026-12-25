// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! `assembler.spec.ts` has 83 tests; so has its port.

#[test]
fn every_test_of_the_original_is_ported() {
    let port = include_str!("assembler_spec.rs");
    assert_eq!(port.lines().filter(|line| *line == "#[test]").count(), 83);
}
