// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The kernel with chips and parts made for the tests.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "these are tests, also outside the test functions"
)]

mod arrows;
mod faults;
mod hostile;
mod islands;
mod load;
mod meters;
mod naive;
mod ring;
mod same;
mod toys;
mod uart;
