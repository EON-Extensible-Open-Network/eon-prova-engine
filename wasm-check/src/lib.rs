// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What `run.mjs` calls. The circuit and the hash it must give are those of the native tests, from the same
//! files: there is one copy of each.

#[path = "../../tests/boards/golden.rs"]
mod golden;
#[path = "../../tests/boards/programs.rs"]
mod programs;

#[no_mangle]
pub extern "C" fn expected_hash() -> u64 {
    golden::HASH
}

/// One run. A run that does not reach its end or has diagnostics traps.
#[no_mangle]
pub extern "C" fn one_run() -> u64 {
    golden::one_run()
}
