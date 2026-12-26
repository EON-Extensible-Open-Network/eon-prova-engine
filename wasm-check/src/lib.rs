// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What `run.mjs` calls. The circuit and the hash it must give are those of the native tests, from the same
//! files: there is one copy of each.

#[path = "../../tests/boards/golden.rs"]
mod golden;
#[path = "../../tests/boards/programs.rs"]
mod programs;
#[allow(dead_code, reason = "the tests use more of it")]
#[path = "../../crates/eon-prova-analog/tests/circuits/random.rs"]
mod random;

#[no_mangle]
pub extern "C" fn expected_hash() -> u64 {
    golden::HASH
}

/// One run. A run that does not reach its end or has diagnostics traps.
#[no_mangle]
pub extern "C" fn one_run() -> u64 {
    golden::one_run()
}

/// A pin of a board with a resistor and an LED.
#[no_mangle]
pub extern "C" fn expected_island_hash() -> u64 {
    golden::ISLAND_HASH
}

#[no_mangle]
pub extern "C" fn island_run() -> u64 {
    golden::island_run()
}

/// The solver alone, over 500 random circuits.
#[no_mangle]
pub extern "C" fn expected_solver_hash() -> u64 {
    random::SAME_BITS
}

#[no_mangle]
pub extern "C" fn solver_run() -> u64 {
    random::same_bits()
}
